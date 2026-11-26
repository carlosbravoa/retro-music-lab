# Wave P: reverb, chorus, a master level and a mixer

Written 2026-11-26. Ground rules: `docs/plans/product-round.md`. Wave O
(export and save fidelity) is done; read its report first, it changed the
MIDI export and the checker's known-key lists.

## Why

Songs come out dry and quiet. The SoundFont synth has its reverb and
chorus switched off (`crates/sf2/src/lib.rs`, `enable_reverb_and_chorus =
false`), echo is the only effect, there is no song level, and a five-track
piece rendered with a peak of 0.34. Balancing means scrolling a track list
with small sliders: there is no place that shows every track's level, pan
and sends side by side with meters. Carlos's own workflow already works
around this outside the app (he renders `-reverb.mid` files through
FluidSynth).

## What to build

1. **Reverb send per track, for every kind of sound.** TRACK key
   `reverb=0..100` (a send level; absent means 0).
   - One reverb for the whole song on a send bus, so the tracks share a
     room: header `reverb_type: room|hall|plate` (default `hall`) and
     `reverb_time: <seconds>` if the algorithm has a meaningful one.
     Decide whether SoundFont tracks use rustysynth's own reverb (CC 91)
     and the chips and samples a second one, or everything goes through
     one reverb of ours; one reverb is the better result when the cost is
     acceptable, because a chip lead and a SoundFont pad should sit in the
     same space. Say which and why.
   - Chip and sample tracks need their own signal to be sent: the pan
     lanes already put a non-centred chip track on chip units of its own
     (`crates/chips/src/rack.rs`, `crates/engine/src/playable.rs`); a
     track with a send does the same. With `strict: 1` the chip mix is one
     mono signal: decide (send the whole chip mix by the largest send, or
     no chip reverb) and let the checker say so.
   - Written from scratch or from a permissive crate; state allocated at
     load, nothing allocated in the callback; the tail rings out after
     Stop and at the end of a WAV render (the render adds the tail, up to
     a few seconds, and stops when it falls under −80 dB).
   - On a MIDI device and in the MIDI export the send is CC 91; the MIDI
     import reads CC 91 at a track's start into `reverb=`.
   - The NSF export cannot carry it: the export's status line and the
     checker say so when a NES track has a send.

2. **Chorus send per track**, `chorus=0..100`, the same way (CC 93 on a
   device and in the export). If one chorus for every kind of sound is
   much more work than the reverb, SoundFont tracks get rustysynth's and
   the checker says a chip track's `chorus=` is heard on a MIDI device
   only.

3. **Old songs stay dry.** A track without the keys sends nothing. If you
   switch rustysynth's effects on, its channels default to a reverb send
   of 40: every channel must be set to the track's value (0 when absent)
   before a note plays, on load, on seek, on reset and in the offline
   render. The before/after render comparison of the ground rules is the
   proof.

4. **New General MIDI songs start with a little room.** The start page's
   General MIDI song and Assist's generated Bass and Comp tracks on a GM
   song get `reverb=20` on melodic tracks and `reverb=10` on drums. Chip
   songs start dry. Templates and demos are unchanged unless you find the
   GM demo better with it (say so).

5. **Master level.** Header `master: <percent>` (default 100, 0 to 200),
   applied before the peak limiter in the live mix and the WAV render,
   with a slider in the mixer's master strip and the Song tab. The
   limiter's gain reduction (`Rack::limiter_gain`, and whatever limits the
   whole mix) is shown next to it, with a clip light that latches until
   tapped.

6. **Normalise on export.** File > Export gets a persisted check item,
   *Normalise audio exports* (on by default): the render is scaled so its
   peak is −1 dBFS (silence is left alone), and the status line says by
   how much (`+9.4 dB`). `--render` keeps writing the raw mix by default
   and takes `--normalize`; it prints peak and rms as today (the
   `gm-composer` skill balances from those numbers). `render.preview` over
   MCP is unchanged.

7. **Mixer.** A fourth dock tab, Mixer (View > Mixer, `--mixer` for
   screenshots), beside Pads, Channels and Check song (`app/src/dock.rs`).
   - One vertical strip per track in track order, scrolling sideways when
     they do not fit: name (tap selects the track), the sound button's
     text, a level meter with peak hold, a volume fader, pan, reverb and
     chorus sends, mute and solo. Then the master strip at the right,
     always visible: master fader, stereo meter, limiter reduction, clip.
   - Meters show each track's own post-fader level. The Channels tab has
     per-voice levels for chips (`Status::voices`); SoundFont tracks need
     a figure too. If rustysynth cannot give a channel's level, derive one
     from the track's sounding notes, velocities and volume and say in the
     manual that SoundFont meters are an estimate. Readings reach the UI
     the way `Status::scope` does (`try_lock`, never blocking the
     callback).
   - Every control is one undo step per gesture (a drag is one step, not
     one per frame), writes the same TRACK keys the track list writes, and
     is heard while it moves. Double-click (double-tap) a fader, pan or
     send resets it. Faders are at least 28 pt wide on touch.
   - A track that has a volume or pan lane shows the lane's current value
     moving and marks the control as automated; dragging it then edits
     the track's base value and says so in the status bar, or is disabled
     with a hint. Pick one.
   - The track list's right-click menu gets Reverb… and Chorus… next to
     Echo, and the Sound tab's Track effects lists them under Echo.

8. **MCP.** The tools that set track attributes accept the new keys;
   `song_info` reports master, reverb type and each track's sends.
   `docs/mcp-tools.md` and the skill's `mcp.md`.

9. **Checker.** `reverb`, `chorus`, `master`, `reverb_type`,
   `reverb_time` are known keys (wave O's lists); values out of range are
   warnings; a song whose render would sit far under full scale gets an
   info line suggesting the master level or normalise, if that can be
   estimated cheaply, otherwise leave it out.

10. **Docs.** Manual: a Mixer section with `docs/img/mixer.png`, the
    Building a song section (reverb and chorus next to Echo), Saving and
    exporting (normalise, the tail). The format spec (three copies), an
    example `skills/retromusiclab-score/examples/mixer.score`, the F1
    list, the README's feature paragraph. `skills/gm-composer/` is
    untracked and not yours to edit; list in the report what its method
    can now drop (the `-reverb.mid` step).

## Tests

- A track with `reverb=60` renders a tail after its last note; the same
  track without the key does not, and renders the samples it rendered
  before the wave.
- A chip track and a SoundFont track with sends both reach the reverb.
- The audio-thread test (`crates/engine/tests/audio_thread.rs`) passes
  with reverb and chorus active.
- `master: 50` halves the render's peak when the limiter is idle; the
  normalised export peaks at −1 dBFS.
- The MIDI export has CC 91 and CC 93; a MIDI file with them imports into
  `reverb=` and `chorus=`.
- Mixer: a fader drag is one undo step and changes `vol=`; solo and mute
  match the track list; the strip count follows the tracks.
- Audio load: print the callback's load for `--demo gm` and for
  `~/Music/apex-overdrive.score` with every track at `reverb=40`, before
  and after (the status bar's audio load figure, or a timing of the
  offline render), and put the numbers in the report.

## Not in this wave

EQ, compression, per-track insert effects, automation lanes for the sends,
audio export formats (wave Q).

## Report

Run 2026-11-26, unattended, on `main`.

### Commits

1. `e1bb1b1` sf2: rustysynth patched with per-channel send buses and level meters
2. `9965bf6` sound: one reverb and one chorus for every track, a master level and limiter, normalised exports (items 1-3, 5, 6, 8, 9)
3. `ef7647a` mixer: a Mixer tab with a strip per track and the master strip; new GM songs start with a little room (items 4, 5, 7)
4. `19a45cd` docs: the mixer, reverb and chorus, normalised exports (item 10)
5. this report

The engine, format, MIDI, checker, export and MCP parts share the score
keys and `Playable`, so they went in one commit; the UI and the start
defaults share `ui.rs`, so they went in another.

### Decisions where the brief was open

- **One reverb of ours for everything.** rustysynth renders all 16
  channels into one stereo pair, so a per-track SoundFont send needs the
  synth's insides. `vendor/rustysynth` is rustysynth 1.3.8 (MIT) with one
  addition in `synthesizer.rs` (marked "Retro Music Lab patch"): each
  channel's dry signal goes, at a level of its own, to stereo reverb and
  chorus buses the caller gets, and each channel's peak is measured per
  block. `[patch.crates-io]` points the workspace at it; it is excluded
  from the workspace lints and listed in `docs/licenses.md`. rustysynth's
  own effects stay off, which also avoids two traps of switching them on:
  every channel defaults to CC 91 = 40, and FluidR3's instruments carry
  their own reverb sends, so even CC 91 = 0 would not be dry. The reverb
  (`engine::fx`) is Freeverb-style: eight damped combs and four all-passes
  per side after a pre-delay, the input summed to mono, with its comb
  feedback computed from `reverb_time` (seconds to fall 60 dB). Rooms:
  room (smaller filters, 6 ms pre-delay, darker, 0.8 s), hall (22 ms,
  2.2 s), plate (no pre-delay, bright, denser, 1.6 s); `reverb_time` is
  0.2 to 10 s. Cost: see the load numbers below.
- **Chorus for every kind of sound too**: with the buses in place it cost
  nothing extra to route; two modulated taps per side (14 ms and 18 ms,
  4 ms deep, LFOs 0.5-0.7 Hz).
- **Sends are post-fader and post-pan** (the volume is in the velocities,
  the pan in the unit's or the voice's gains). A chip or sample track with
  a send plays on units of its own, as a panned one does.
- **strict: 1 sends the whole chip mix at the largest chip track's send**
  (rather than no chip reverb); the checker says so on each chip track that
  sends.
- **Old songs take the old path.** The effects run only while the song has
  a send or a tail still rings; otherwise `Synths::render_add` is the code
  it was. The GM demo stays dry (the demos must render the same bytes).
- **The whole mix had no limiter, only a hard clamp** after the 0.8 output
  gain. `master:` is applied there, then a peak limiter on the whole mix
  (instant attack, 200 ms release, no change below full scale), then the
  clamp. No file in the comparison set reaches full scale there, so all
  render as before.
- **The WAV tail**: only for a song with sends and no `--seconds`; after the
  usual length + 1 s the render goes on in 1024-frame blocks until a
  block's peak is under -80 dBFS, at most 6 s more.
- **CC 91 / CC 93** go to a MIDI device and into the MIDI export only when
  some track sends (then 0 on the dry ones, so a player's default reverb
  does not wash them); a song without sends writes exactly the file it
  wrote before (checked for the 13 songs in `~/Music`). A shared channel
  takes its first track's sends, as with CC 7. The import reads CC 91 /
  CC 93 before a channel's first note (`reverb=40` -> 51 -> 40 round-trips
  for every value 0..100).
- **Normalise**: a settings key `normalize_exports` (default 1), a check
  item in File > Export; -1 dBFS is 0.8913; the status line ends
  `normalised +8.6 dB`. `--render` keeps the raw mix and prints
  `normalised by +8.6 dB` before its usual line when given `--normalize`
  (`--normalise` works too). `render_preview` over MCP is not normalised
  (it does get the tail of a song with sends).
- **Automated controls are editable**: the fader edits the track's own
  value, shows the lane's value at the playhead as a mark plus `auto`, and
  the status bar says the lane still applies.
- **Heard while it moves**: a new `Command::SetSongMix` swaps in the same
  notes with another mix without stopping sounding notes (the old
  `SetSong` stops them, which is what the track list's sliders did on every
  frame of a drag; they use the new command now too). Pans, sends and the
  master level move at once; a new volume is heard from the next note (as
  with a volume lane); a held chip note on the shared units keeps its unit,
  so a chip track's first pan away from the centre is heard from its next
  note.
- **One undo step per gesture**: `Document::edit_merge` (join the last step
  when the label matches, whatever the time); a press starts a step, also
  when it did not move the value yet.
- **Meters**: SoundFont tracks from the patched synth (per channel, the sum
  of its voices' block peaks: exact for one note, high for chords); chip
  and sample tracks estimated from their channels' levels times a per-chip
  output measured with one note (`chips::rack::chip_level`). Both scaled
  like the output (0.8 x master). They reach the UI as atomics the UI swaps
  to zero (max since the last read), never a lock.
- **The Mixer tab is last in the tab row** (after Check song), so the dock's
  tab order and its state tests stay as they were.
- **MCP**: no tool set track attributes before (agents rewrote the song),
  so there is a new `mix_set` (a track's vol, pan, reverb, chorus; the
  song's master, reverb_type, reverb_time); `song_info` reports them.
- **Start defaults**: `presets::start_song` (start page and File > New)
  and Assist's new tracks on a song whose preset is `gm` get `reverb=20`
  (drums 10) on SoundFont tracks; a chip sound on a GM song stays dry.
- **Checker**: warnings for out-of-range or unreadable `reverb=`,
  `chorus=`, `master:`, unknown `reverb_type:`, bad `reverb_time:`; info
  lines for strict chip sends and for NES sends (no NSF effects). The
  "render would sit far under full scale" info is left out: the level
  depends on the SoundFont's samples, so there is no cheap estimate.
  Unknown header keys were never warned about; `known_keys::HEADER`
  documents the ones the engine reads.
- **Commit trailer**: the commits carry the two lines of
  `product-round.md` (Fable 5.2) as the ground rules ask; the session that
  ran this wave was Opus 5.5.

### What the brief got wrong

- "If you switch rustysynth's effects on, its channels default to a reverb
  send of 40": also the SoundFont's instruments add their own reverb sends,
  so CC 91 = 0 would not have been dry either.
- "`Rack::limiter_gain`, and whatever limits the whole mix": nothing limited
  the whole mix (a hard clamp after the chip limiter); there is a master
  limiter now.
- "The tools that set track attributes": there were none; `mix_set` is new.
- The track list's pan slider only shows on General MIDI tracks although
  chip tracks pan since wave K; left as it was, the mixer pans every track.
- `--play` with `--screenshot` never finishes (the binary from before this
  wave does the same), so the screenshots show still meters.

### Left out

- The Android README (the product round forbids touching the Android repo);
  the touch behaviour is in the manual (finger-sized strips, 30 pt faders,
  double-tap resets).
- The quiet-render info line (above).

### Checks

- `cargo test --workspace`: 334 passed, 0 failed. `cargo clippy --workspace
  --all-targets -- -D warnings`: clean. `cargo build --release -p
  retromusiclab`: ok. Android `cargo check` and `cargo clippy -D warnings`
  for `aarch64-linux-android`: clean.
- Old files sound the same: the five demos, the nine example scores that
  existed before and the 13 songs in `~/Music` render byte-identical WAVs
  with the binary from before the wave and after the last commit (the
  demos, fugue, apex-overdrive and the three older examples also against
  the round's baseline renders); `--check` output identical for all of
  them; `--export-midi` byte-identical for the 13 songs.
- Tests for the brief's list: a chip track with `reverb=60` rings after its
  last note and after Stop, the same track without the key (or with
  `reverb=0`) renders the very same samples; a chip and a SoundFont track
  both reach the reverb; strict sends; the audio-thread test runs with
  sends on chip, sample and SoundFont tracks, a plate room and `master: 80`
  (no allocation, no lock; `fx.rs` and the patched synthesizer are in the
  lock scan); `master: 50` halves the peak and a normalised export peaks
  at -1 dBFS; the WAV tail; CC 91 / CC 93 in the export and back from a
  file; a fader drag (pointer events through egui) is one undo step that
  lowers `vol=`; mute and solo are the track list's; the strip count
  follows the tracks; Assist's comp track gets `reverb=20` on a GM song.
- Audio load (median of seven `--render` runs to /dev/null, minus the
  0.13 s a one-note song takes to start, divided by the audio rendered;
  one core of this machine):
  | | before | after |
  |---|---|---|
  | `--demo gm` (no sends) | 0.59 % | 0.63 % |
  | `demo-gm.score`, every track `reverb=40` | 0.59 % | 0.89 % |
  | `apex-overdrive.score`, every track `reverb=40` | 1.60 % | 1.94 % (129.7 s with its tail) |
  The 0.04 % without sends is the channel metering in the synth.
- Screenshots at 1280x800 and `--scale 2 --size 1056x660` of the mixer and
  the Song tab: they fit; at the tablet size the dock is short, so the
  sound button leaves the strip and the fader is short until the dock's
  edge is dragged up. `docs/img/mixer.png` is the 1280x800 one.
- The snap was not built; no new crates.io dependency, and `vendor/` is in
  the git checkout the snap builds from.

### What `skills/gm-composer/` can drop

Its `-reverb.mid` step: write `reverb=` (and `chorus=`) on the TRACK lines
instead (20 on melodic tracks and 10 on drums is the app's own start), set
`reverb_type:` / `reverb_time:` for the piece, and either export with
`--export-midi` (CC 91 / CC 93 are in the file, so FluidSynth's reverb
follows them) or render in the app with `--render out.wav --normalize`,
which also replaces balancing the overall level by hand (`master:` does it
in the file).

### What to try

Desktop:
1. Open `skills/retromusiclab-score/examples/mixer.score`, View > Mixer,
   press play: the meters move, the Pad's tail rings on after Stop.
2. Drag the Pad's rev send while it plays: the room grows without the pad
   stopping; release, Ctrl+Z: the whole drag goes back in one step.
3. Double-click a fader: back to 100. Double-click a send: back to 0.
4. Draw a volume lane on a track: its fader shows `auto` and a blue mark
   that moves with the playhead; drag the fader: the status bar says the
   lane still scales it.
5. Drag the master fader to 200 on a loud song: `limit` shows a reduction
   and the clip light stays red until you tap it.
6. Song tab: switch the Reverb room to plate and the decay to 4 s.
7. File > Export > WAV audio with Normalise on: the status line ends with
   `normalised +x dB`; turn it off and export again for the raw mix.
8. File > Export > MIDI file of the example and open it in another player:
   CC 91 / CC 93 on each channel; open the `.mid` in the app: the sends are
   back as `reverb=` / `chorus=`.
9. Start page > General MIDI: every track already has a little room
   (`reverb=20`, drums 10); a chip song starts dry.
10. `~/Music/fugue-in-g-minor.score`: sounds exactly as before until you
    give it sends.

Tablet: View > Mixer; the strips are finger-sized and the faders 30 pt
wide; drag the dock's top edge up for longer faders; double-tap resets a
control; tap a strip's name to select that track.

### Review fixes

The review ran the mixer at `--scale 2 --size 1056x660` on a five-track
song with lanes and found the strips cut off by the piano (M and S half
hidden, about 20 pt of fader), the master strip's texts overlapping its
fader and clip box, and the roll squeezed to one row.

- **Compact layout** for a body shorter than a whole strip
  (`Metrics::strip_min`: name, a fader of 70 pt (90 on touch), pan,
  reverb, chorus, M and S, the margins; the master strip's own minimum is
  included). The master is a fixed row at the top (slider, stereo meter,
  `pk`, `limit` reduction, clip light), then one row per track (name, meter,
  volume, pan, reverb, chorus, M, S; 28 pt high on touch), scrolling
  vertically. The vertical strips are drawn only when they fit, so M and S
  are never half visible. Both layouts share the control code.
- The master strip places its rows from fixed positions (labels at the
  top, chips and clip at the bottom, the four texts beside the fader
  only as tall as the minimum leaves room for), so nothing overlaps.
- In a window under 560 pt the mixer opens at most 40 % of the area high
  (the roll now shows several rows at the tablet size); a tall window
  opens as before. The top edge still drags it taller, and the strips come
  back once they fit.
- `RML_MIXER_METERS=1` feeds fixed readings (peaks, a -2.0 dB limiter,
  -0.6 dB on the chips) so screenshots show long texts.
- Looked at: a five-track song (the example with lanes and `reverb=45` on
  every track) and `concerto-four-violins.score` (10 tracks), at 1280x800
  (vertical strips, unchanged apart from the master's texts) and at
  `--scale 2 --size 1056x660` (compact rows).
- Tests: the layout at every body height from 60 to 520 pt (compact only
  when a strip would not fit; vertical faders never under their minimum and
  never past the bottom), and a compact volume drag is one undo step.
  `cargo test --workspace` 336 passed; clippy, release build, Android check
  and clippy clean.
