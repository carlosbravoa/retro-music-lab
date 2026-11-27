---
name: retromusiclab-score
description: Write, edit and validate music for Retro Music Lab, the Linux chiptune/GM music maker, in its plain-text `.score` v2 format (NES, Game Boy, C64 SID, Atari POKEY and General MIDI instruments, sections, per-note chip effects). Use when the user asks for a song, theme, jingle, loop, bass line, drum part or arrangement for Retro Music Lab or for one of those chips, wants a `.score` file written or fixed, or wants an agent to edit the song open in the running app through its MCP server. Covers the format, chip constraints, the headless validator (`retromusiclab --check`) and the MCP workflow.
---

# retromusiclab-score — compose for Retro Music Lab

Retro Music Lab plays `.score` v2 files: one note per line, instruments defined in the
same file, four emulated chips plus a SoundFont. An agent can write a complete
song as text, validate it without a window or audio, and hand it to the app or
push it into the running app over MCP.

## When to use

- "Write an NES boss theme / a Game Boy title loop / a SID bass line."
- "Add drums / a counter melody / a B section to this .score."
- "Fix this score, it sounds wrong" (run the checker first).
- Editing the song a user has open in Retro Music Lab (use the MCP tools).

For plain MIDI ⇆ text conversion with no instruments, the `midi-score` skill is
enough. For generating in the style of an existing MIDI corpus, `game-music`
produces v1 scores that Retro Music Lab opens directly; add `## INSTRUMENT` blocks to
give them chip sounds.

## Workflow

1. **Read the references once per session.** `score-format-v2.md` (syntax) and
   `chips.md` (what each chip can do, instrument parameters, kits, presets).
   `examples/demo-<chip>.score` are short, correct songs to copy from;
   `examples/song-building.score` shows the playback settings together.
2. **Decide the palette first.** Pick the chip, then write the `## INSTRUMENT`
   lines from the templates in `chips.md` before any notes. One instrument per
   role: lead, bass, drums (kit=basic), optionally a chord/arp part.
3. **Write the song.** Header, instruments, `## SECTION`s, then one `## TRACK`
   per part. Keep it 8–32 bars; use sections with `repeat=` instead of pasting
   bars. Write notes in bar order.
4. **Validate.** `scripts/retromusiclab.sh --check song.score` (finds the binary;
   see below). Fix every `error`, read every `warning`; `OK` or `OK with N
   warning(s)` means it will play. Exit code 1 on errors. A warning about an
   unknown block or attribute means the file is from a newer build (or has a
   typo): it is kept on save but does nothing here. Then, if useful,
   `scripts/retromusiclab.sh song.score --render out.wav --seconds 20` to listen
   or inspect the WAV.
5. **Deliver.** Save the `.score` next to the user's files, or if the app is
   running push it with the MCP `song_replace` tool, then `song_check` and
   `transport_play`. The app keeps every MCP edit as an undo step.

## Finding the binary

`scripts/retromusiclab.sh` tries, in order: a `target/release` build in
`$RML_REPO` (default `~/extended/devel/retro-music-maker`),
`~/.cargo/bin/retromusiclab`, `retromusiclab` on PATH, a `target/debug` build,
and the snap last. The snap may be older and cannot read `/tmp`: when it is
the one found and an argument is under `/tmp`, the script says so first;
keep scratch files under your home directory then. If none exists:
`cd <repo> && cargo build --release -p retromusiclab`.

Headless flags, no window or audio device needed:

```
retromusiclab song.score --check                   # validate, exit 1 on errors
retromusiclab song.score --render out.wav --seconds 20 # offline render
retromusiclab song.score --render out.wav --normalize  # whole song (+ reverb tail), peak at -1 dBFS
retromusiclab song.score --render out.flac --normalize # by extension: .wav .flac .mp3 .ogg (tags: title, artist:, album:)
retromusiclab song.score --render out.mp3 --quality best # MP3/OGG: low|standard|best; WAV/FLAC: --bits 16|24
retromusiclab song.score --stems stems/ --format flac  # one file per playing track, all the mix's length
retromusiclab song.score --nsf out.nsf             # NES tracks as a looping NSF
retromusiclab --demo nes --save nes.score          # write a demo to study
retromusiclab song.mid --save song.score           # MIDI -> .score (GM tracks)
retromusiclab song.score --export-midi out.mid     # .score -> MIDI, as a MIDI device plays it
retromusiclab song.score --save out.mid            # the same: --save picks by extension
```

The MIDI file carries `vol=` / `pan=` and the lanes as CC 7 / CC 10, the
`reverb=` / `chorus=` sends as CC 91 / CC 93, section
sound swaps as program changes, `key:` as a key signature, `slide=` as pitch
bend and `vib=` as CC 1. Saving keeps note spellings (`Bb4` stays `Bb4`),
`#` comments and exact positions (`02.0625`), so `--save` twice gives the
same file.

## Composition rules that matter on these chips

- **One voice per note on real hardware.** By default (no `strict: 1`) a chip
  instrument takes chords: up to 8 notes at once, each on its own channel,
  adding chips as needed; `poly=N` sets the limit and `poly=1` forces a mono
  voice. With `strict: 1` instruments are mono unless `poly=` is set, and
  overlapping notes steal each other. The classic chiptune way to a chord is
  `arp=0,4,7` on one note, or separate tracks; use that when the song must
  fit the real chip.
- **Voice budget is optional.** A real NES has 2 pulse + 1 triangle + 1 noise
  (+ the DMC sample channel),
  a Game Boy 2 pulse + 1 wave + 1 noise, a C64 3 voices of any waveform, a
  POKEY 4 channels (a 16-bit `pair=1` instrument takes 2). By default Retro Music Lab
  adds another copy of the chip when a song needs more, and drums ring
  together; the checker only mentions it as info. Only when the user asks for
  hardware accuracy put `strict: 1` in the header: then one chip's limits
  apply, overflow is a checker error, and on NES/Game Boy drums share the
  noise channel so a hit cuts the previous one (same-tick hits: hats give way
  to kick and snare). Stay within the real budget in that case.
- **Bass on NES is the triangle** (no volume envelope, one octave lower than it
  looks is fine). On Game Boy use `voice=wave wave=bass`. On C64 a filtered saw.
- **Key.** Always set `key:`; the app's Snap key, the harmony tools and the
  checker use it, and it spells the notes the app writes (flats in flat
  keys: `Bb4` in G minor). Scales: `major`, `minor`, `harmonic minor`,
  `melodic minor`, `dorian`, `phrygian`, `lydian`, `mixolydian`, `locrian`,
  `major pentatonic`, `minor pentatonic`, `blues`, `chromatic` (`D dorian`,
  `A minor pentatonic`, `E blues`). `minor` already accepts the raised sixth
  and seventh (F# and G# in A minor). A section that modulates gets its own
  key on its SECTION line, `key="Bb major"` (the key its written notes are
  in, before any `transpose=`; a transposed last chorus needs no key=).
  Stay diatonic except deliberate passing tones; `--check --all` lists
  every out-of-key note per track and section.
  Write note names the way the music reads (`F#4` as G minor's leading
  tone, `Bb4` as its third); a save keeps them. `F##4` and `Bbb3` parse.
- **GM programs** by number or name: `program=68` or `program=Oboe`
  (`program="Acoustic Grand Piano"`; all 128 in `chips.md`).
- **No rests.** Leave the time empty; `r` is an error.
- **Velocity** is 1..127 and shapes software envelopes; `v100` normal, `v80`
  for off-beats, `v120` accents. NES triangle ignores it.
- **Durations** are in beats (quarters) regardless of time signature; a 16th at
  4/4 is `0.25`. Leave small gaps (`0.375` instead of `0.5`) so repeated notes
  retrigger on chips with no release.
- **Tempo** 120–180 for action, 80–110 for calm. 4/4 unless asked.
- **Time signature changes.** `time_signature:` is bar 1's; `## TIME 17
  6/8` changes it from written bar 17 on (until the next TIME line), `##
  TIME 8 2/4` then `## TIME 9 4/4` is one short bar. Beats stay quarter
  notes: a 6/8 bar has beats `01.00` to `03.50`, and with TIME lines a
  position past its bar's end is an error. A pickup is a short bar 1:
  `time_signature: 1/4` plus `## TIME 2 4/4` (no bar 0).
- **Song-building tricks without copying notes** (details in
  `score-format-v2.md`, "Playback settings"): `echo=0.75 echo_n=2` on a TRACK
  line for a dotted-eighth echo on the lead; an `## AUTOMATION track=N
  param=volume` block (after the tracks) for fades and a quieter verse, and
  `param=pan` (-100..100) to move a track across the stereo field (chip
  tracks too, unless `strict: 1`);
  `inst=0:2` on a SECTION line so the lead switches sound in the chorus;
  `transpose=+2` on the last chorus's SECTION line for the key change.
- **Play order instead of copies.** A section that comes back is written
  once; a `## PLAY` line after the SECTION lines says the order:
  `## PLAY  Intro  Verse  Chorus  Verse  Chorus  Break  Chorus+2`
  (`+2` transposes that pass, `x2` plays it twice, names with spaces in
  quotes). With a PLAY line only the named sections play, so put every bar
  in a section. `song_info` reports `play` and `played_bars`.
- **Room and level.** `reverb=0..100` and `chorus=0..100` on a TRACK line
  send it to the song's one reverb and chorus (every kind of sound: chips,
  samples and General MIDI share the room); `reverb_type: room|hall|plate`
  and `reverb_time: <seconds>` in the header shape it. `reverb=20` on GM
  melodic tracks and `10` on drums is a natural start; chip songs usually
  stay dry or take a little on leads and pads. `master: <percent>` (0–200)
  raises or lowers the whole mix before the limiter; a quiet render (peak
  well under 1) wants it, or `--render --normalize`. A track without the
  keys sends nothing, so old songs sound as they did.
- **Tags.** `artist:` and `album:` in the header (free text, beside
  `title:`) go into an audio export's tags (FLAC/OGG comments, MP3 ID3v2,
  WAV LIST/INFO) with the year and the encoder name.
- **On a hardware synth.** When the user plays songs on a MIDI device, a chip
  sound can name what it becomes there: `gm=81` (a GM program) or
  `gmkey=Snare` (a drum on channel 10). A noise track written at pitches
  maps onto kick/snare/hats/crash by octave without it. The chips ignore both.
- **Samples.** `## INSTRUMENT n "kick" sample="kick.wav" root=C4` plays a WAV
  (pitched from `root`, `loop=1` to sustain); `kit=sample Kick="k.wav"
  Snare="s.wav"` is a drum kit of WAVs; on NES add `chip=nes voice=dpcm` to
  play them on the DMC channel as 1-bit DPCM. Paths are relative to the score. Only
  use files the user has; `--check` warns about missing ones. Details in
  `score-format-v2.md`, "Samples", and `chips.md`.
- **Effects per note** when the chip supports them: `arp=0,3,7`, `slide=+2`
  (portamento into the note), `duty=25` (NES/GB), `vib=5/0.3`, `cut=0.5`
  (staccato). Lead lines gain life from `vib` on held notes and `duty` changes
  between phrases.

## Minimal complete file

```
# SCORE v2
title: Cave loop
tempo: 140 bpm
time_signature: 4/4
key: A minor
preset: nes

## INSTRUMENT 0  "lead"   chip=nes  voice=pulse  duty=25  env=lead  vib=5/0.15/0.25
## INSTRUMENT 1  "bass"   chip=nes  voice=tri    env=bass
## INSTRUMENT 2  "drums"  chip=nes  voice=noise  kit=basic

## SECTION "A"  bars=1-2  repeat=4

## TRACK 0  "Lead"   channel=0  program=80  instrument=0
001:01.00  A4   0.75  v100
001:02.00  C5   0.75  v96
001:03.00  E5   1.50  v100  vib=5/0.3
001:04.50  D5   0.375 v90
002:01.00  C5   0.75  v100  slide=+2
## TRACK 1  "Bass"   channel=1  program=38  instrument=1
001:01.00  A2   0.75  v110
001:02.00  A2   0.375 v100
001:03.00  E2   0.75  v110
001:04.00  G2   0.75  v100
## TRACK 2  "Drums"  channel=9  program=0  instrument=2  Percussion
001:01.00  Kick    0.25  v120
001:01.50  HiHatC  0.25  v70
001:02.00  Snare   0.25  v110
001:02.50  HiHatC  0.25  v70
```

## Editing the open song over MCP

When Retro Music Lab is running it serves MCP at `http://127.0.0.1:7878/mcp`
(register once: `claude mcp add --transport http retromusiclab http://127.0.0.1:7878/mcp`).
The tools are listed in `mcp.md`. Typical loop: `song_info` → `song_get` →
`instrument_list` / `instrument_add` → `track_add` / `track_replace` /
`notes_add` → `song_check` → `transport_loop` + `transport_play` → `file_save`.
Prefer `track_replace` and `notes_add` over `song_replace` for changes to an
existing song, so the user's other tracks and undo history stay intact. The
Assist tools (`assist_drums`, `assist_accompany`, `assist_fill`,
`arrange_vary`, `arrange_counter_line`) do in one call what would take many
note lines; use them for scaffolding, then refine by hand.

## Files in this skill

| File | Content |
|---|---|
| `score-format-v2.md` | the format, verbatim from the Retro Music Lab repo (`docs/score-format-v2.md`) |
| `chips.md` | per-chip voices, instrument parameters, templates, kits, drum names, GM programs, assist style names |
| `mcp.md` | MCP endpoint and tool table (`docs/mcp-tools.md`) |
| `scripts/retromusiclab.sh` | locates the binary and runs it |
| `examples/demo-*.score` | one 8-bar demo per chip and one GM, generated by `retromusiclab --demo <chip> --save` |
| `examples/song-building.score` | a 16-bar NES song built from one 4-bar idea with the playback settings: tempo change, echo, volume automation, a section sound swap and a transposed section |
| `examples/midi-device.score` | four Game Boy bars written to sound right on a hardware GM synth too: an arpeggio chord sound with `gm=`, a noise track at pitches (the drum ladder), a noise snare with `gmkey=Snare`, a SoundFont pad with a volume swell and a pan lane |
| `examples/g-minor-subject.score` | a four-bar GM subject and answer in G minor: flats from the key and sharps for raised degrees, comments on lines and blocks, GM programs by name (`program=Oboe`), a slide and vibrato that a MIDI export writes as pitch bend and CC 1; the answer's section is `key="D minor"`, so the checker passes it clean |
| `examples/play-order.score` | twelve written bars of GM pop that play as twenty-four through a `## PLAY` line: verse and chorus twice, a break in its own key (`key="D dorian"`), the last chorus a tone up (`Chorus+2`) |
| `examples/mixer.score` | an 8-bar GM and chip song mixed in the file: a hall reverb with its time, reverb and chorus sends on a SoundFont pad, a chip lead and the drums, pan, volumes and a master level |
| `examples/time-signatures.score` | fifteen NES bars in three metres: a one-beat pickup (`time_signature: 1/4`, `## TIME 2 4/4`), a 4/4 verse, one 2/4 bar, a 6/8 bridge (beats `01.00` to `03.50`) and the chorus back in 4/4 |
| `examples/dpcm-kit.score` | an 8-bar NES song with a DPCM kick and snare on the DMC channel (`kit=sample`, per-key `Snare_rate=`) under noise hats; the WAVs are not in the repo, so `--check` warns until you add `dpcm-kit.samples/kick.wav` and `snare.wav` |

The repo copy lives at `skills/retromusiclab-score/` in the Retro Music Lab repo;
`scripts/install-skill.sh` there copies it to `~/.claude/skills/`.
