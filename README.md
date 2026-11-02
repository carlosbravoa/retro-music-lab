# Chipsmith

A retro music maker for Linux. Jam on the PC keyboard, let the app snap your
timing and keep you in key, arrange with real emulated chips (Atari POKEY,
C64 SID, NES, Game Boy) mixed with General MIDI SoundFont instruments, and
let a coding agent co-edit the open song over MCP.

Songs are plain text (`.score` v2, see `docs/score-format-v2.md`) and export
to standard MIDI. Full scope and milestones: `SCOPE.md`.

## Status: M0-M4 done, M5 in progress

- Loads `.score` (v1/v2) and `.mid`, saves `.score`.
- Plays through a SoundFont (rustysynth) and clean-room chip cores (NES 2A03,
  Game Boy APU, Atari POKEY; C64 SID in progress) with a sample-accurate
  sequencer, tempo map, loop, metronome, mute, undo/redo.
- Instruments: per-chip templates and drum kits, 60 Hz envelopes, vibrato,
  arpeggio and duty macros, per-note effects (`arp=`, `slide=`, `duty=`...).
  Not bound to the hardware by default: extra chip units are added when a chip
  runs out of voices, any sound takes chords (up to 8 notes, or its `poly=`)
  and drums ring together; the mix of several chips goes through a peak
  limiter, so it is turned down rather than clipped when it passes full scale. `strict: 1` in the header (Song tab: Hardware
  accurate) keeps one real chip, with one note per sound unless `poly=` says
  otherwise, voice stealing and drums cutting each other on the shared
  channel.
- Piano roll with mouse editing (click adds, drag moves, edge resizes, drag a
  box on empty space to select, Delete), time and row zoom (pinch on touch), copy / cut / paste of notes (also as
  `.score` lines on the system clipboard), scale rows shaded in the song key,
  one-tap undo / redo buttons (↶ ↷ in the transport) and an undo history
  (Edit > History), context hints in the status bar, tracker
  grid view (Tab), live recording over the loop with count-in and grid
  quantize (Ctrl+R), scale lock and chord mode on the PC keyboard.
- Assist panel: drum patterns per style and a Fill button, chord progression
  to bass + comp/arp/pad tracks, quantize strength/swing, humanize, strict
  chiptune, key detection, chords per bar in the roll header, out-of-key
  outlines, snap strong beats to chord tones.
- Arrangement strip: sections (select = loop that section), add, rename,
  move, duplicate, repeat (plays the bars n times; the roll shows the later
  passes as ghosted copies with an x2 badge) / unroll, delete bars, Vary menu (diatonic 3rds,
  octaves, invert, thin, retrograde, accents) and counter-line to a new track;
  per section a Key… menu (play it transposed, modulate its notes to another
  key, ±1 / ±12) and a Sounds… menu (other sounds for some tracks).
- Song building without copying notes (see "Building a song"): tempo
  changes, track echo, a volume automation lane, section sound swaps and
  transpose, song swing; a Check song panel (View > Check song) with a Go
  button per finding; WAV export in the background.
- MIDI in from any controller (or every one at once) and a virtual
  `Chipsmith in` port: notes play and record at their velocity, channel 10
  into the drum track, sustain pedal, Start/Stop; 16 pads on the numeric
  keypad and on screen (View > Pads) for drums, scale notes, chords, fixed
  notes and samples.
- Your own WAV samples (see "Samples"): pitched or looped sample sounds, kits
  of WAVs, and the NES's fifth channel (DPCM and 7-bit PCM); a song folder
  keeps its samples in `<song>.samples/`.
- MIDI out to a hardware synth per track (`MIDI out` instrument) or for all
  GM tracks (`--midi-all` or the checkbox); MIDI export carries chip effects
  as CC hints (CC1 vibrato, CC70 duty, CC65/5 slide).
- Settings persist in `~/.config/chipsmith/settings` (MIDI ports, grid,
  metronome, velocity, octave, SoundFont path, last file, pad banks).
- Offline render to WAV (`--render`, or File > Export > WAV audio with
  progress in the status bar), demo songs per chip (`--demo nes`).
- NSF export of the NES tracks (`--nsf out.nsf`, or File > Export > NSF):
  a register-stream NSF that plays in NES music players and on the console,
  looping. It is what Hardware accurate plays: echoes, section sounds,
  transpose, swing, volume automation and tempo changes included, DPCM
  samples at `$C000` when they fit in 16 KB. General MIDI and other chips
  are left out, and 7-bit PCM too (it needs `$4011` writes at the sample
  rate); the status bar names what was left out.
- MCP server for coding agents (see `docs/mcp-tools.md`).
- UI: HiDPI aware (auto-detected, `--scale 2`, `--size 1920x1080`, Ctrl+= / Ctrl+-), system
  fonts, menus, transport bar with tempo/time signature/key, track list with
  mute/solo/volume and rename, Sound / Assist / Song tabs, an instrument
  editor with envelope graph and chip-specific controls, user preset library
  and song templates (`File > Save as template`), on-screen keyboard with the
  key map (or two octaves of big touch keys with octave buttons and a
  two-finger pan: View > Big piano keys), velocity lane, oscilloscope, a
  channel view of every chip (View > Channels), native file dialogs, welcome
  screen.

## Android tablets

The Android port lives next to this repo in `../chipsmith-android` (Gradle +
vendored SDL2 + `cargo ndk`); it links this `app` crate as a library, so app
changes here reach the APK on the next `./gradlew assembleRelease` there. See
its README for the build, what differs on a tablet (file browser, multi-touch
piano) and how to verify it on the emulator. MIDI in and out work there over
USB OTG (a keyboard and an interface together through a hub), with hot-plug
and the saved ports reconnecting when they show up.

## Install

Snap (strict confinement, bundles the FluidR3 GM SoundFont and fonts):

```sh
snapcraft                      # builds chipsmith_<version>_amd64.snap with LXD (needs ~15 GB free)
sudo snap install --dangerous chipsmith_*.snap
sudo snap connect chipsmith:alsa          # for hardware MIDI out
chipsmith
```

## Build and run

```sh
cargo build --release
./target/release/chipsmith song.score            # or song.mid
./target/release/chipsmith song.score --play     # start playing
./target/release/chipsmith song.score --render out.wav --seconds 20
./target/release/chipsmith --demo gm --midi-out DOREMiDi --midi-all   # hardware GM synth
./target/release/chipsmith --midi-in all                              # play from every MIDI input
./target/release/chipsmith --no-mcp                                   # without the MCP server
```

Headless, no window or audio device:

```sh
chipsmith song.score --check                        # validate; exit 1 on errors
chipsmith song.mid --save song.score                # convert
chipsmith --demo c64 --save demo.score              # write a demo to study
chipsmith song.score --nsf song.nsf                 # NES tracks as an NSF
cargo install --path app --locked                   # puts chipsmith in ~/.cargo/bin
```

UI cost: `CHIPSMITH_FRAME_STATS=1` prints the CPU time per frame every second
(building the shapes, of which the piano roll, tessellating, painting, and
the number of meshes, each one GL draw) and a total at exit, with vsync off;
`--frames N` without `--screenshot` quits after N frames:
`CHIPSMITH_FRAME_STATS=1 chipsmith --demo nes --play --frames 600`.

## MIDI input

Song tab > Input picks a MIDI input port, `all inputs`, or none (`--midi-in
name` or `--midi-in all` for one run); the choice is remembered. The desktop
build also opens a virtual ALSA port, `Chipsmith in`, that any program can
send to: `aconnect 'Arturia KeyStep' 'Chipsmith in'` routes a keyboard to it,
and `aplaymidi -p 'Chipsmith in' song.mid` plays a file into it. Notes play
the selected track like the PC keyboard (scale lock and chord mode apply) at
the controller's velocity, and record and step-record the same way. With
`Channel 10 plays the drum track` on (the default), notes on channel 10 go to
the song's drum track whatever track is selected, and record there. The
sustain pedal (CC 64) holds notes, CC 120/123 stop everything, and MIDI
Start / Continue / Stop drive the transport. Program change, pitch bend and
other controllers are ignored. A dot in the status bar flashes on MIDI
activity; `CHIPSMITH_MIDI_LOG=1` prints every message to stderr. On
Android the ports are USB MIDI devices (OTG); there is no virtual port.

## Pads

Sixteen pads, laid out like the numeric keypad (`7 8 9 -` / `4 5 6 +` /
`1 2 3 Enter` / `0 . * /`), each play a sound rather than a pitch: the
Drums bank has kick on `1`, snare on `2`, hats on `3` and `6`, toms, crash
and ride; the Scale bank plays the song key's degrees from the tonic above
middle C (`1` is I, `8` the octave); the Chords bank plays diatonic triads
(`1`-`7` = I to vii°). The bank follows the selected track (drums or
melodic) until you pick one; NumLock cycles them. Hold keypad `+` for
accented (velocity 127) or `-` for soft (55) hits, and Shift with a pad for
note repeat on the grid. View > Pads (`--pads`) shows them on screen above
the piano; there several fingers can play at once, Accent and Soft latch,
`⟳ Repeat` turns on note repeat, and right-click (or `✎ Edit`, then tap) a
pad gives it another sound. The pads have their own track (`plays:` in
their header): on Auto, drum pads play the song's drum track and scale or
chord pads a melodic one (the selected track when it fits), so you can play
drums on the pads and the lead on the keyboard at once; or pick one track
for every pad. Pads record like keys, into the track they play on. The panel's header
collapses it to one line (`▸ Pads`) or hides it (`✕`), and its top edge
drags to resize it. A pad's menu also offers Note… (a fixed pitch whatever
the key) and Sample (one of the song's sample sounds, played on the track
that uses it); the Samples bank fills itself with the song's sample sounds,
up to 14 (the other two pads are Accent and Soft).

## Samples

Any WAV (8/16/24/32-bit or float, mono or stereo, any rate) can be a sound:

- **File > Import sample…**, or drop a `.wav` on the window (desktop): a new
  sound named after the file, on a new track, playing the file at its own
  speed on C4 and pitched from there.
- **Sound tab > + New sound > Sampler**: a WAV for this track, a kit of WAVs
  (add drums in the editor and pick a file for each; each plays once to its
  end), or the NES DMC.
- In the instrument editor, **Sample…** replaces the file; Root sets the key
  that plays it unchanged, Loop holds it while the key is down, and the
  envelope sliders shape it (2 ms attack by default, so nothing clicks).
- **NES DMC**: Voice > DMC: DPCM samples encodes the WAV to the console's
  1-bit delta format at one of its 16 rates (Rate; lower is grittier and
  leaves room to pitch up), DMC: 7-bit PCM plays it as games did through
  `$4011`. With Hardware accurate on it is the fifth NES channel, one sample
  at a time, and it shows as DPCM in View > Channels.

Until the song is saved the sound points at the original file; saving copies
it into `<song name>.samples/` beside the `.score` and the file refers to it
there, so the folder can be moved or shared whole. A missing file plays
silence and shows as a warning (red in the editor, and in Check song). On
Android the Sample… button opens the in-app file browser on the app's
documents folder.

## Channels

View > Channels opens a strip above the piano with the hardware channels of
every chip side by side (NES Pulse 1, Pulse 2, Triangle, Noise; Game Boy
Wave; SID Voice 1-3; POKEY Ch 1-4), each with the sound, the track and the
note on it and a level bar that dims while the note rings out. In Hardware
accurate mode there is one group per chip; by default extra chips show up as
`#2`, `#3`, so you see when a song needs more than the real chip.

## Building a song

The tricks every chiptune uses to stretch a four-bar idea, as settings that
leave the written notes alone (they are kept in the `.score` file, the MIDI
export writes what they sound like, and the checker counts them):

- **Tempo changes.** Right-click a bar number in the roll (or a bar row in
  the grid; long-press on touch) for Tempo change here; the change shows as
  an orange flag with its bpm. The Song tab lists them (tap a position to go
  there, drag the bpm, ✕ removes) and adds one at the playhead's bar. The
  time signature stays one per song.
- **Echo.** Sound tab > Track effects > Echo (or the track's right-click
  menu): delay in beats with 1/8, dotted 1/8, 1/4 and 1/4T shortcuts, each
  repeat's volume and the number of repeats. The roll outlines the echoes
  faintly on the selected track. Freeze echo to notes writes them as real
  notes and turns the echo off, in one undo step.
- **Volume lane.** Vol, left of the velocity lane (or View > Volume lane),
  opens a lane per track: click adds a point, drag moves it, right-click
  removes it, double-click clears the lane. Values are linear between points;
  chips read the level at each note's start.
- **Sections.** Select a section in the strip: Key… plays it transposed (a
  `+2` badge appears after its name in the roll header), Modulate to… rewrites
  its melodic notes degree for degree from the song key, ±1 / ±12 move them;
  Sounds… gives tracks another sound inside the section. Drum tracks are never
  transposed.
- **Swing.** The Song tab's swing slider (0-60 %) plays every second grid
  note late; recording takes the swing out before quantizing.
- **Ghost notes.** View > Ghost notes (on by default) draws the other tracks
  faintly behind the selected one; drums only behind drums.
- **Check song.** The status bar shows `✓ check` or `N warnings`; click it
  (or View > Check song) for the list, with Go to select the track and notes
  of each finding.

`skills/chipsmith-score/examples/song-building.score` uses all of them.

## Learning the app

Start jamming on the start page (also File > New) sets up a looping NES
beat with scale lock on, so you can play along at once.
Help > Tutorials (also listed on the start page) walks through the main
features in five short interactive guides: your first beat, recording a
melody, bass and chords with Assist, shaping a sound, arranging and
exporting. Each step ticks itself off when you have done it. F1 lists every
shortcut. `chipsmith --tutorial first-beat` starts one from the command line.

## For coding agents

`skills/chipsmith-score/` is a Claude Code skill that teaches an agent the
`.score` v2 format, each chip's parameters and kits, the `--check` validator
and the MCP workflow. Install it for every session with
`scripts/install-skill.sh` (copies it to `~/.claude/skills/`). With the app
running, `claude mcp add --transport http chipsmith http://127.0.0.1:7878/mcp`
lets the agent edit the open song (see `docs/mcp-tools.md`).

Needs SDL2 and OpenGL development libraries and a GM SoundFont. The app looks
for `$CHIPSMITH_SF2`, then `assets/*.sf2`, then the usual system locations
(`/usr/share/sounds/sf2/`).

Right-click a note for chip effects (arpeggio, slide, duty, vibrato). Ctrl+E
step-records at the playhead. Ctrl+Shift+L loops the selected bars.

Keys (F1 in the app lists them): Space play/stop · Home / End to start / last bar · Ctrl+R record · Ctrl+L loop ·
Ctrl+M metronome · Ctrl+K scale lock · Ctrl+H chord mode · Tab roll/grid ·
Ctrl+S save · Ctrl+O open · Ctrl+Z / Ctrl+Y undo/redo (or ↶ ↷ in the
transport; the roll and grid scroll to the change) · Ctrl+A select all ·
Ctrl+C / Ctrl+X / Ctrl+V copy, cut, paste (at the playhead's bar) ·
Ctrl+Shift+V paste after the track's last note · Ctrl+D duplicate selection ·
Delete remove selection · F2/F3 velocity · PageUp/PageDown octave (also oct
and vel in the status bar) · Esc all notes off and clear the selection. Piano
keys: `Z`–`/` from C3, `Q`–`]` from C4. Numeric keypad: the pads (NumLock
next bank, hold `+` / `-` for accent / soft, Shift+pad repeats). In the roll: drag on empty space to
box-select (Shift adds, Ctrl toggles), Alt+drag or middle-drag pans, wheel
scrolls pitch, Shift+wheel scrolls time, Ctrl+wheel zooms time, Ctrl+Shift+wheel
or Alt+wheel zooms the rows, click the bar
header to seek, right-click empty space to paste there. In the grid: arrows
move the cursor, piano keys write a note and advance, Ctrl+C / Ctrl+V copy
the cell and paste at the cursor.

## Layout

```
crates/score    .score v2 model, parser/writer, MIDI import/export
crates/sf2      SoundFont synth wrapper
crates/chips    chip cores (M1)
crates/engine   sequencer, playable snapshot, document + undo
app/            SDL2 + egui application
tests/scores    conformance corpus (must round-trip text and MIDI)
docs/           format and tool documentation
```

## Tests

```sh
cargo test
scripts/ci.sh      # what CI runs: tests, clippy, release build, --check on the examples, Android lib check
```
