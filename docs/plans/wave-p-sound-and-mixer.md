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
