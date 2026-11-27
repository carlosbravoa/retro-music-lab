# The `.score` format, v2

Plain text, one note per line, readable and editable by a person or an LLM
with no tooling. v2 is a strict superset of the v1 format produced by the
Python `retro-music-maker` engine and the `midi-score` skill: every v1 file is
a valid v2 file, and a v2 file without the new blocks is a valid v1 file.

```
# SCORE v2
title: Cave Theme
artist: Carla Chip
album: Underground
source: cave.mid
tempo: 150 bpm
time_signature: 4/4
grid: 1/16 note (4 units per beat)
key: A minor
swing: 10%
preset: nes
length_bars: 20
tracks: 2

# Columns:  bar:beat  note  dur(beats)  velocity  [effect=value ...]

## INSTRUMENT 0  "lead"   chip=nes  voice=pulse  duty=50  env=fast-decay  vib=4/0.3
## INSTRUMENT 1  "bass"   chip=nes  voice=tri
## INSTRUMENT 3  "drums"  sf2=gm    bank=128  program=0

## SECTION "intro"  bars=1-4
## SECTION "A"      bars=5-12  repeat=2

## TEMPO 013:01.00  170 bpm

## TRACK 0  "Lead"  channel=0  program=80  instrument=0  notes=3
005:01.00  E5      0.25  v100
005:01.25  G5      0.25  v96   arp=0,3,7
005:01.50  A5      0.50  v100  slide=+2  duty=25

## TRACK 1  "Drums"  channel=9  program=0  instrument=3  notes=2  Percussion
005:01.00  Kick    0.25  v110
005:01.50  HiHatC  0.25  v70
```

## Header

`key: value` lines before the first `##` block. Unknown keys are preserved.

| key | meaning |
|---|---|
| `tempo` | initial tempo in bpm (later changes: `## TEMPO`) |
| `time_signature` | `num/den`, the signature of bar 1 (later changes: `## TIME`); beats in the body are always quarter notes |
| `grid` | resolution the file was written at; the parser accepts any beat fraction |
| `key` | a tonic and a scale, e.g. `A minor`, `Bb major`, `F#m`, `D dorian`, `A minor pentatonic`, `E blues` (see "Keys and scales"); used by the checker, Snap key, the scale shading, the pads, chord mode and the harmony helper, and it decides how note names are spelled (see "Note lines"). A MIDI export writes its key signature. Text that is not a key is kept as written and treated as no key |
| `swing` | percent: a note starting exactly on the second grid unit of each pair (the off-beat sixteenth at `grid: 4`, the off-beat eighth at `grid: 2`) plays late by that percent of half a unit; 0–60 is the useful range. Recording takes it out again before quantizing |
| `preset` | default chip for new tracks: `gm`, `nes`, `c64`, `atari`, `gameboy` |
| `strict` | `1` for hardware accuracy: one real chip per type (voices are stolen instead of adding a chip) and drums cut each other on the shared channel; the checker treats overflow as an error. Off by default. |
| `master` | the song's level in percent, `0`–`200` (default `100`), applied to the whole mix before the master limiter (see "Reverb, chorus and the master level"). A WAV export can also be normalised |
| `reverb_type` | the song's one reverb room: `room`, `hall` (default) or `plate` |
| `reverb_time` | the reverb's decay in seconds (to fall 60 dB), `0.2`–`10`; default the room's own: room 0.8, hall 2.2, plate 1.6 |
| `artist` | who made the song: free text, written into the tags of an audio export (FLAC and OGG comments, MP3 ID3v2, the WAV's LIST/INFO chunk) with the title, the year and `Retro Music Lab` as the encoder |
| `album` | the album or collection the song belongs to, free text, for the same tags |
| `length_bars`, `tracks` | informational, recomputed on write |


## Keys and scales

`key:` (and a section's `key=`) is a tonic (`C`, `F#`, `Bb`...) and a scale:

| scale | notes in C | also written |
|---|---|---|
| `major` | C D E F G A B | nothing, `maj`, `ionian` |
| `minor` | C D Eb F G Ab Bb (+ A, B) | `m`, `min`, `aeolian`, `natural minor` |
| `harmonic minor` | C D Eb F G Ab B | `harmonic`, `harm` |
| `melodic minor` | C D Eb F G A B | `melodic` |
| `dorian` | C D Eb F G A Bb | |
| `phrygian` | C Db Eb F G Ab Bb | |
| `lydian` | C D E F# G A B | |
| `mixolydian` | C D E F G A Bb | `mixo` |
| `locrian` | C Db Eb F Gb Ab Bb | |
| `major pentatonic` | C D E G A | `pentatonic`, `pentatonic major` |
| `minor pentatonic` | C Eb F G Bb | `pentatonic minor` |
| `blues` | C Eb F Gb G Bb | |
| `chromatic` | every note | `none` |

Case and spacing do not matter (`Dm`, `D min`, `F# maj`, `A minor
pentatonic`, `g HARMONIC minor`).

- **`minor` means all three minors when notes are judged**: the natural
  scale plus the raised sixth and seventh (F# and G# in A minor) are in key
  for the checker, the out-of-key outline and Snap key (a played G# stays).
  The roll shades the natural notes and the raised two fainter; chords, the
  Scale and Chords pads and Assist build on the natural minor (V major is
  still available by name in a progression). `harmonic minor` and `melodic
  minor` written out mean exactly that scale.
- **Chords** are triads of scale tones two steps apart; the pentatonic
  scales, the blues and chromatic use their parent major or minor (A minor
  pentatonic: A minor's chords). The Scale pads play the scale's notes (five
  per octave for a pentatonic, six for the blues), then octaves.
- **Chromatic** puts no constraint on notes (nothing is out of key, Snap key
  moves nothing) but its tonic still spells notes and builds chords (on its
  major scale).
- **Key signature** in a MIDI export: a mode takes its parent major's (D
  dorian: none, written as C major); the minors, minor pentatonic and blues
  the minor key's; major pentatonic and chromatic the tonic's major.

## Blocks

- `## INSTRUMENT id "name" k=v ...` — a synth definition. Needs `chip=` (`nes`,
  `c64`, `atari`, `gameboy`) or `sf2=` (a SoundFont id, `gm` = the bundled one).
  Other keys are chip specific (`voice`, `duty`, `env`, `vib`, `sweep`, `wave`,
  `filter`...) or SoundFont (`bank`, `program`). `bank=128` or `kit=` mark a kit.
  A sample instrument needs neither: `sample="file.wav"` (or `kit=sample`, below)
  makes it play on the sampler (see "Samples").
  `program=` takes a GM number or name (`program=Oboe`, `program="Acoustic
  Grand Piano"`, as on TRACK lines); the file keeps the number.
  Any chip or sample sound may also say what it plays on a MIDI device
  (Setup > Output): `gm=N` (0..127) is its General MIDI program there, instead
  of the one the app picks for the chip voice; `gmkey=K` (a key 0..127 or a drum
  name such as `Snare`) makes it percussion on channel 10 with every note on
  that drum. Without `gmkey=`, a noise sound written at pitches on a melodic
  track plays a drum ladder there: below C3 kick (36), C3–B3 snare (38),
  C4–B4 closed hat (42), C5–B5 open hat (46), C6 and up crash (49). Drum kits
  keep their own keys. The chips themselves ignore both keys.

  ```
  ## INSTRUMENT 4  "snare"  chip=nes  voice=noise  env=0,0.12,0,0  gmkey=Snare
  ## INSTRUMENT 5  "lead"   chip=c64  wave=saw  gm=81
  ```
- `## SECTION "name" bars=a-b [repeat=n] [transpose=+n] [key="Bb major"] [inst=t:i,...]` —
  arrangement labels, 1-based inclusive; `repeat=`, `transpose=` and `inst=`
  are playback settings and `key=` the section's own key (see below). `repeat=n` plays the section's bars n
  times in a row: later bars (and the song) play later, notes, tempo changes
  and automation inside the section repeat with it, and the MIDI, WAV and NSF
  exports write the repeats out. Repeated sections must not overlap (an
  overlapping one plays once). Positions in the file are always the written
  bars.
- `## PLAY name name+2 name x2 ...` — the order the sections play in (see
  "Play order" below). Written after the SECTION lines.
- `## TEMPO bar:beat N bpm` — tempo change at that position.
- `## TIME bar num/den` — from written bar `bar` on, bars have that
  signature, until the next TIME line (see "Time signatures" below).
  Written after the PLAY lines, before the TEMPO lines.
- `## AUTOMATION track=N param=volume|pan` — followed by `bar:beat value` lines; see
  "Playback settings" below.
- `## TRACK [idx] "name" channel=N program=N [instrument=id] [notes=N] [k=v...] [Percussion]`
  `channel=9` is percussion. `instrument=` picks a `## INSTRUMENT`; without it the
  track is a General MIDI track playing `program`, a number 0..127 or a GM
  name (`program=Oboe`, `program="Acoustic Grand Piano"`; case, spaces and
  punctuation do not matter; the full list is in the skill's `chips.md`). A
  saved file writes the number. Other keys: `vol=` (percent, 0..150; a MIDI
  device and a MIDI export get it as CC 7, `vol=100` = 100), `pan=` (−100..100,
  CC 10), `reverb=` and `chorus=` (send levels 0..100, CC 91 / CC 93; see
  "Reverb, chorus and the master level"), `mute=1`, `solo=1` and the echo keys
  below. `notes=` and `idx` are informational.

The keys each block understands are listed in one place,
`score::known_keys` (`crates/score/src/model.rs`); `--check` warns about any
other key on a TRACK, SECTION, TEMPO, TIME or AUTOMATION line, naming the line and
the key (`track 0 "Oboe": glow=40 is not a TRACK attribute`), and the
file keeps it.

## Time signatures

The header's `time_signature:` is bar 1's. A `## TIME <bar> <num>/<den>`
line changes it at a bar line: from that written bar on, every bar has the
new signature until the next TIME line. `num` is 1..255 and `den` a power
of two (1, 2, 4, 8, 16, 32, 64); a TIME line on bar 1 is the same as the
header, and two on one bar are an error. TIME lines may sit anywhere in
the file (the writer puts them after the PLAY lines); positions are read
with all of them in force.

```
time_signature: 4/4
## TIME 8   2/4     # one short bar before the chorus
## TIME 9   4/4
## TIME 17  6/8     # the bridge
## TIME 25  4/4
```

Beats in positions and durations stay quarter notes, whatever the
signature: a 3/4 bar has beats `01.00` to `03.75`, a 6/8 bar (three
quarters) `01.00` to `03.50` in eighths (the fourth eighth is `02.50`), a
2/4 bar `01.00` and `02.00`, a 7/8 bar `01.00` to `04.00`. In a song with
TIME lines a position past the end of its bar is an error that names the
bar's signature (`position '008:03.00' is past the end of bar 8: the bar is
2/4, its beats (quarter notes) run from 01.00 to before 03.00`); a song
without them keeps the old rule (a beat past the bar runs on into the next).

A pickup (an upbeat) is a short first bar: `time_signature: 1/4` with
`## TIME 2 4/4` is a one-beat upbeat; the song's first full bar is bar 2.
There is no bar 0.

Sections, the play order, repeats, tempo changes and automation are all
written in these bars; a MIDI export writes a time signature event at
every change (on every pass of a repeated section or play order entry),
and a MIDI file's time signature events become TIME lines. The metronome
clicks the signature's own beat with the bar's first beat accented: every
quarter in x/4, every eighth in x/8 with the start of each group lighter
(6/8, 9/8 and 12/8 in threes, 7/8 as 2+2+3, other x/8 in twos), 5/4 and
5/8 as 3+2, 7/4 as 4+3. The count-in is one bar of the signature at the
record point.

## Playback settings (non-destructive)

These change what plays, not the written notes; playback, the MIDI export and
the checker apply them the same way.

- **Echo** — TRACK keys `echo=<beats>` (delay, e.g. `0.75` for a dotted
  eighth), `echo_vol=<percent>` (each repeat's velocity as a percent of the one
  before, default `50`) and `echo_n=<repeats>` (default `1`, at most 16). Every
  note gets delayed, quieter copies, dropped past the end of the song. The MIDI
  export writes them as notes.

  ```
  ## TRACK 0  "Lead"  channel=0  program=80  instrument=0  echo=0.75  echo_n=2
  ```

- **Section sound swaps** — `inst=0:2,1:3` on a SECTION line: notes of track 0
  that start in the section play instrument 2, track 1 plays instrument 3 (pairs
  of 0-based track index and `## INSTRUMENT` id). Sections should not overlap;
  the first matching one wins. A chip sound can stand in on any track; a
  SoundFont sound only on a General MIDI melodic track (it changes the
  channel's program). Echoes keep their written note's sound.

  ```
  ## SECTION "B"  bars=5-12  inst=0:2,1:3
  ```

- **Section transpose** — `transpose=+2` (semitones, −48..48) on a SECTION
  line plays the melodic notes that start in the section higher or lower;
  drum tracks (`channel=9`, kits) are not moved. The classic last-chorus key
  change without copying notes.

  ```
  ## SECTION "C2"  bars=17-24  transpose=+2
  ```

- **Section key** — `key="Bb major"` on a SECTION line: inside the section
  that key is the key (any text `key:` takes, quoted when it has a space).
  The checker judges the section's notes in it, Snap key, the roll's scale
  shading, the pads, chord mode and the chord display use it, notes are
  spelled in it, and a MIDI export writes a key signature change at its
  start and back to the song's after it. `key=` names the key the notes are
  **written** in: with `transpose=` on the same section the written notes
  are judged against the section key before transposing (and the export's
  signature is the transposed, sounding key). A last chorus a tone up needs
  only `transpose=+2`: its written notes are still in the song key, so
  nothing is flagged.

  ```
  ## SECTION "Middle"      bars=11-12  key="Bb major"
  ## SECTION "Last chorus" bars=65-84  transpose=+2
  ```

- **Play order** — a `## PLAY` line names the sections in the order they
  play:

  ```
  ## PLAY  Intro  Verse  Chorus  Verse  Chorus  Break  Chorus+2
  ```

  Names are section names, quoted when they have spaces (`"Verse 1"`).
  `+n` / `-n` right after a name (`Chorus+2`, `"Verse 1"-3`) plays that pass
  transposed by n semitones on top of the section's own `transpose=` (drum
  tracks are not moved, as for sections); `xN` after it (`Chorus x2`,
  `Chorus+2 x2`) plays it N times there (1..64). A section's own `repeat=`
  still applies each time it is played. With a PLAY line the song is
  exactly that sequence: bars outside every section, and sections not
  named, do not play (the checker lists them as info). Without one the song
  plays from bar 1 to the end with in-place repeats, as before. A name that
  matches no section is a checker error and that entry is skipped. Several
  PLAY lines join in order, so a long order wraps. A name that itself ends
  in `-2` or `+2` is matched whole when a section is called that (else it is
  that section transposed); the writer quotes such names.

  Everything that plays follows the order: playback, a MIDI device, the WAV
  and audio exports, the MIDI export and the NSF. Each pass plays the tempo
  and the volume and pan lanes of the written bars it plays (set again
  where the order jumps), its section's sound swaps and key (a MIDI export
  writes the key signature at each pass). Positions in the file stay the
  written bars; an app edit of a later pass edits the written notes.

  The racing track of the format report: a last chorus a tone up without
  writing its 16 bars twice.

  ```
  ## SECTION "Intro"        bars=1-8
  ## SECTION "Verse"        bars=9-24
  ## SECTION "Pre-chorus"   bars=25-32
  ## SECTION "Chorus"       bars=33-48
  ## SECTION "Break"        bars=49-56
  ## SECTION "Solo"         bars=57-64

  ## PLAY  Intro  Verse  Pre-chorus  Chorus  Break  Solo  Chorus+2
  ```

- **Volume automation** — a block after the tracks, one per track and
  parameter, with one `bar:beat value` point per line (value 0–100, a percent
  of the track's level). Linear between points, flat before the first and
  after the last. Chips have no continuous volume, so the level is read at
  each note's start (a held note keeps its level); a MIDI device as the
  sound output and the MIDI export get it as CC 7 while it moves (the
  track's `vol=` times the lane: `vol=100` with the lane at 60 is CC 7 = 60).
  `track=` is the 0-based track index.

  ```
  ## AUTOMATION track=0 param=volume
  001:01.00  100
  005:01.00  60
  009:01.00  100
  ```

- **Pan automation** — the same block with `param=pan`, values −100 (left)
  .. 0 (centre) .. 100 (right). While the lane exists it is the track's pan
  (the TRACK line's `pan=` applies to tracks without one). It moves
  SoundFont tracks while they play, every track on a MIDI device (CC 10),
  and chip tracks on the speakers: a chip track that is not centred (`pan=`
  not 0, or a lane with a point off centre) plays on chip units of its own,
  panned with an equal-power law (a centred track sounds exactly as without
  pan). With `strict: 1` (one real chip, one mono mix) a chip track's pan
  is heard on a MIDI device only, and the checker says so. The MIDI export
  writes CC 10. Files without a pan lane are unchanged.

  ```
  ## AUTOMATION track=2 param=pan
  001:01.00  -100
  003:01.00  100
  ```

- **Reverb, chorus and the master level** — the song has one reverb and
  one chorus that every track shares, so a chip lead and a SoundFont pad
  sit in the same room. TRACK keys `reverb=<0..100>` and `chorus=<0..100>`
  are how much of the track goes to each (a send after the track's volume
  and pan; absent means 0: a track without them sends nothing, and a song
  where no track sends renders exactly as it did before the keys existed).
  The header picks the room (`reverb_type: room|hall|plate`, default
  `hall`) and its decay (`reverb_time: <seconds>`). `reverb=20` is a little
  room, `40` a clear space, `70` and up a wash. A chip or sample track with
  a send plays on chip units of its own (as a panned one does); with
  `strict: 1` the chips are one mono mix, so the whole chip mix is sent at
  the largest chip track's send, and the checker says so. The tail rings
  on after Stop and after the last note of a WAV export (the export adds up
  to 6 s, until the tail falls under −80 dBFS). A MIDI device and a MIDI
  export get the sends as CC 91 and CC 93 at the start (0 on tracks without,
  once any track sends; a song without sends writes none), and a MIDI file's
  CC 91 / CC 93 before a channel's first note come back as `reverb=` and
  `chorus=`. An NSF cannot carry them (the export and the checker say so).
  `master: <percent>` in the header (0–200, default 100) scales the whole
  mix before the master limiter, which holds peaks under full scale and
  leaves anything below it untouched.

  ```
  master: 130
  reverb_type: hall
  reverb_time: 2.5
  ## TRACK 0  "Pad"   channel=0  program=89  reverb=45  chorus=30
  ## TRACK 1  "Lead"  channel=1  program=80  instrument=0  reverb=20
  ```

## Samples

An instrument can play WAV files (PCM 8/16/24/32-bit or float, mono or
stereo, any rate; stereo is mixed to mono):

```
## INSTRUMENT 7  "kick"   sample="kick.wav"  root=C4  loop=0  gain=100
## INSTRUMENT 8  "pad"    sample="pad.wav"   root=A3  loop=1200-48000  env=0.3,0,1,0.8
## INSTRUMENT 9  "mykit"  kit=sample  Kick="kick.wav"  Snare="snare.wav"  HiHatC="hat.wav"
```

- `sample=` — the file. A relative path starts at the score file's folder.
  When the app saves a song, it copies every sample from elsewhere into
  `<song name>.samples/` beside the score and writes that relative path, so
  the folder is self-contained.
- `root=` — the key at which the sample plays at its own speed (default
  `C4`); other keys play faster or slower (`2^((key-root)/12)`).
- `loop=` — `0` plays once (default), `1` loops the whole file while the note
  is held, `start-end` loops those frames of the WAV.
- `gain=` — percent, default `100` (for chips `gain` is a factor 0..2).
- `env=` — like the chips; the default is a 2 ms attack, full sustain and a
  50 ms release. Note-off enters the release.
- `poly=` — notes at once (default 8, also with `strict: 1`: a sampler is not
  hardware and the checker does not count its voices).
- `kit=sample` — drum keys map to files (`Kick=`, `Snare=`, any GM drum name
  or `n36=`). Each plays once at its own speed, to its end.

A missing or unreadable file is a checker warning; that voice is silent.

**NES DMC.** On `chip=nes`, `voice=dpcm` plays a sample on the console's
fifth channel as 1-bit delta modulation (encoded at load, as the hardware
would play it), `voice=pcm` as 7-bit direct PCM at the WAV's own rate:

```
## INSTRUMENT 4  "dmc kit"  chip=nes voice=dpcm kit=sample Kick="kick.wav" Snare="snare.wav" Snare_rate=13
## INSTRUMENT 5  "bass"     chip=nes voice=dpcm sample="bass.wav" root=C3 rate=9 loop=1
## INSTRUMENT 6  "voice"    chip=nes voice=pcm sample="hey.wav"
```

`rate=0..15` is the hardware rate (NTSC: 0 = 4.2 kHz … 15 = 33.1 kHz,
default 15); in a kit `Kick_rate=` sets one key's rate. A pitched DPCM note
plays at the table rate nearest to `rate` moved by the key against `root`,
so leave headroom (rate 15 cannot go higher). DPCM has no volume: velocity
and `env` only start and stop it; PCM follows velocity. With `strict: 1` the
DMC is one voice, so DMC notes cut each other; otherwise extra chips are
added as for the other channels.

## Note lines

```
bar:beat  note  dur  vNN  [effect=value ...]   # comment
```

- `bar:beat` 1-based; `001:01.00` is the first downbeat, `003:02.50` is bar 3
  halfway through beat 2. The writer uses as many decimals as the position
  needs, at least two: the exact value when it has at most six (a 64th is
  `01.0625`), else the fewest that name the same tick (a triplet is `01.333`).
  Durations follow the same rule.
- `note`: pitch name with sharps or flats (`C4` = MIDI 60, `F#3`, `Db3`),
  double sharps and flats (`F##4`, `Bbb3`), a raw number `n60`, or on
  percussion tracks a GM drum name: `Kick Snare Clap HiHatC HiHatP HiHatO
  TomLo TomMid TomHi Crash Ride Cowbell Tamb ...` (full list in
  `crates/score/src/notes.rs`). The octave goes with the letter: `B#3` is
  MIDI 60, `Cb5` is MIDI 71. `r` is not a note: rests are not written, the
  time between notes is simply empty.
- Spelling. A note keeps the name it was written with. Notes the app writes
  (entered, recorded, transposed, from a MIDI file) are spelled for the
  `key:`: the key's own notes take its letters (G minor: G A Bb C D Eb F),
  raised degrees are sharps or naturals and lowered ones flats. In a major
  key (C): C# Eb F# Ab Bb; in a minor key (A): Bb C# D# F# G#, so G minor
  has F#, C#, B natural and E natural, and the Neapolitan Ab. Modes follow
  their family (lydian, mixolydian, major pentatonic, chromatic: major;
  dorian, phrygian, the minors, minor pentatonic: minor; blues and locrian
  write the flat fifth as a flat). Inside a section with a `key=` its notes
  are spelled in that key. Without a key, or with text that is not a key,
  notes are spelled with sharps. An edit that changes a note's pitch spells
  it for the key again.
- `dur` in beats (quarter notes). `vNN` velocity 1..127.
- Effects are optional `key=value` tokens, one note's worth:

| effect | meaning |
|---|---|
| `arp=0,3,7` | fast arpeggio over these semitone offsets (chip style) |
| `arpspeed=1` | frames of 60 Hz per arpeggio step for this note (over the sound's `arpspeed=`) |
| `slide=+2` | glide up (or down) by semitones from the note's start, over the chip's 0.12 s; on a MIDI device and in a MIDI export it is pitch bend |
| `duty=25` | pulse duty for this note (12, 25, 50, 75) |
| `vib=4/0.3` | vibrato rate Hz / depth semitones |
| `vol=...` | envelope override |
| `cut=0.5` | cut the note after this many beats (staccato) |

`#` starts a comment when preceded by whitespace (so `C#4` is still a note).
Blank lines are ignored. Comments survive a save: a full-line comment in
the header stays before the header line it preceded (or at the end of the
header); one inside a block, and a comment at the end of a note line, stay
with the note that follows or carries them (deleting the note deletes
them); a comment before a `##` line stays before that block, and one at
the end of an automation point's line or before it stays with the point.
The `# SCORE v2` line and the `# Columns:` legend are the writer's own and
are not repeated. Blank lines and alignment are the writer's. Content from a newer build is kept, not lost:
unknown `k=v` attributes on SECTION, TRACK, TEMPO, TIME, AUTOMATION and
INSTRUMENT lines stay on their line, and an unknown `## BLOCK ...` line is kept together with its
body lines (up to the next `##`) and written back verbatim after the known
blocks. Playback ignores both; the checker warns about them.
