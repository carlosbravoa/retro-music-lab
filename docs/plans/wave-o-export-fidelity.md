# Wave O: exports and saves keep what the song says

Written 2026-11-26. Ground rules: `docs/plans/product-round.md`.

## Why

A song balanced in the app plays flat and centred in any other player, the
command line cannot write a MIDI file, and saving rewrites the file in ways
its author did not ask for. Every finding is in
`docs/format-report-fugue.md` (sections 1 and 5 and the addendum), each
with the probe that showed it. Reproduce each one before fixing it and
keep the probe as a test.

## What to build

1. **Track volume and pan reach the MIDI export.** A TRACK line's `vol=`
   and `pan=` go out as CC 7 and CC 10 at tick 0 (`crates/score/src/midi.rs`,
   which today writes only the automation lanes). Use the mapping the MIDI
   device output uses (the slider's default is CC 7 = 100), from one shared
   function. A lane with a point at tick 0 wins over the track value. On a
   shared channel (drums on 10) follow the device output's rule: the first
   track sets CC 7 and CC 10, the others fold their volume into velocity.
   The MIDI import reads a CC 7 and CC 10 at the start of a track back into
   `vol=` and `pan=`, so MIDI to score to MIDI keeps the balance.

2. **Section sound swaps reach the MIDI export.** `inst=t:i` on a SECTION
   becomes a program change (and bank select when needed) at the section's
   start and the track's own program again at its end, for every repeat
   pass. A chip sound standing in sends the GM program the device output
   would send (`gm=`, else the nearest one); a percussion sound moves the
   notes to channel 10 for those bars as the device output does. Share the
   code with the device output rather than writing the mapping twice.

3. **Key signature.** The export writes a key signature meta event from
   `key:` (major and minor; other text writes none). The import fills
   `key:` from one when the file has it.

4. **Slides as pitch bend.** The device output already plays `slide=` as
   pitch bend; the export writes CC 65 and CC 5. Make the export write
   pitch bend (with the RPN bend range first, and back to centre after the
   note) so both agree, and keep `vib=` as CC 1. Then make the documents
   say what happens: `skills/retromusiclab-score/chips.md` says GM tracks
   ignore every effect but `cut`, the manual says "CC65/5 slide". If the
   `midi-score` skill or the conformance corpus depends on the CC form,
   keep the import reading both.

5. **MIDI from the command line.** `--export-midi out.mid` (headless, like
   `--render`), and `--save` chooses by extension: `.mid` / `.midi` writes
   a MIDI file, anything else a `.score`. `--save out.mid` writing score
   text into a `.mid` is the bug. Update the usage text, the manual's
   command line section, the README and the skill.

6. **Note names keep their spelling.** Today every flat is saved as a
   sharp and the checker, `song_info` and the roll report sharps.
   - One function spells a pitch for a key (`crates/engine/src/theory.rs`
     has `PC_NAMES`; the writer is in `crates/score`, so the function
     belongs where both can call it): the key's own notes take the key's
     letters (G minor has Bb and Eb), and chromatic notes follow the usual
     practice (raised degrees as sharps or naturals, lowered ones as
     flats: F# and C# in G minor, Db in C major is your decision, write it
     down). No key means sharps, as today.
   - The writer, the checker's messages, `song_info` and the other MCP
     texts, the roll's note labels and status lines (`C#4 → D4 (Snap
     key)`), the keyboard strip and the clipboard text all use it.
   - A note written with a spelling the function would not choose (`E#4`,
     `Cb5`, a flat in a sharp key) keeps it: store the written name with
     the note only when it differs from the default (the note's `effects`
     attrs can carry it without a new field, if that stays invisible to
     the effect menus, the checker and the MIDI export; otherwise a field).
     An edit that changes the pitch drops it.
   - Double accidentals parse (`F##4`, `Bbb3`) and round trip.
   - Probe: `~/Music/fugue-in-g-minor.score` through `--save` has the same
     note names as the original, line for line.

7. **Comments survive a save.** Full-line `#` comments in the header stay
   where they were among the header lines. A full-line comment inside a
   block and a trailing comment on a note line stay with the note that
   follows or carries them, and a comment before a `##` line stays before
   that block. The `# SCORE v2` and `# Columns:` lines the writer produces
   are not duplicated. Deleting a note deletes its comment. Say in the
   report where each kind is stored. Probe: the three `# Subject:` lines
   of the fugue are still there after a round trip.

8. **Positions and durations are exact.** The writer prints as many
   decimals as the tick needs (a 64th at `02.0625`, a triplet at
   `01.333` as today when that parses back to the same tick) and no more.
   A test walks every tick of a beat through write and parse.

9. **The checker says what it ignores.** Unknown attributes on TRACK,
   TEMPO, SECTION and AUTOMATION lines are warnings naming the line and
   the key (`reverb=40` on a TRACK and `ramp=2` on a TEMPO pass silently
   today). Known keys are listed in one place per block kind so later
   waves add theirs. `r` as a note still fails, with a message that says
   rests are simply not written.

10. **GM programs by name.** `program=Oboe` (and `program="Acoustic Grand
    Piano"`, case and spaces forgiven) parses on TRACK and INSTRUMENT
    lines; the writer keeps numbers. `skills/retromusiclab-score/chips.md`
    lists all 128 names with their numbers, generated from the table the
    sound picker uses.

11. **The skill's wrapper finds a binary that works.**
    `skills/retromusiclab-score/scripts/retromusiclab.sh` prefers
    `$RML_REPO/target/release`, then `~/.cargo/bin`, then PATH, and the
    snap last; when it does run the snap and an argument is a path under
    `/tmp` it says the snap cannot read `/tmp` before running.

12. **Docs.** The format spec (three copies), the manual's Saving and
    exporting section and `docs/mcp-tools.md` where a tool's output
    changes. `docs/format-report-fugue.md` is untracked and stays as it
    is: list the findings you fixed, by its numbering, in your report.

## Tests

- Each numbered finding of the report's section 1 as a unit test in the
  crate that fixes it.
- `tests/scores/`: a file with flats in a flat key, an unusual spelling,
  a double accidental, header and inline comments and a 64th position
  round trips byte for byte.
- An export test that parses the written MIDI and finds CC 7, CC 10, the
  key signature, a program change at a swapped section's start and end,
  and a pitch bend for a slide.
- Probes on Carlos's songs (read only): every `~/Music/*.score` gives the
  same `--check` verdict before and after apart from note spellings and
  the new unknown-attribute warnings, and `--save` twice in a row is a
  fixed point (the second save equals the first).

## Not in this wave

Reverb and chorus keys (wave P), per-section keys and the key check (wave
R), phrases, chord shorthand, ornaments, tempo ramps.

## Report

Run 2026-11-26, unattended, on `main`.

### Commits

1. `4b814cf` skill: the wrapper prefers the repo's release build and runs the snap last, warning when the snap is handed a /tmp path (item 11)
2. `fdff419` score: a save keeps what the song says (items 6, 7, 8, 9, 10; spec, skill, chips.md, corpus, example)
3. `0f2e80c` export: a MIDI file plays what the MIDI device plays, and the command line writes one (items 1 to 5; manual, README, mcp-tools)
4. this report

Items 1 to 5 share `crates/score/src/midi.rs` and items 6 to 10 share the
parser and writer, so they went in two commits rather than one per item;
each commit builds, tests and passes clippy on its own (checked with the
later changes stashed).

### Findings of `docs/format-report-fugue.md` fixed

- Section 1: findings 1 (vol/pan in the export), 2 (`--save out.mid`, and
  `--export-midi`), 3 (unknown TRACK/TEMPO attributes, plus SECTION and
  AUTOMATION), 4 (flats saved as sharps; checker, `song_info`, roll), 5
  (comments dropped), 6 (no key signature), 7 (wrapper picks the snap).
- Section 4: the double accidentals row (`F##4`, `Bbb3`).
- Section 5: GM programs by name and all 128 listed; positions keep their
  decimals (`02.0625`).
- Addendum: section sound swaps in the export; `vib=` / `slide=` on GM
  tracks (the export now writes pitch bend and the documents say what
  happens).
- Not in this wave (as the brief says): section 2 (key check, per-section
  keys), section 3 (phrases, chord shorthand, running positions), the rest
  of section 4 (ornaments, gate, tempo ramps, fermata, dynamics, reverb,
  expression, pickup), the quiet mix, an instrument range check, stepped
  lanes, a play order, the key check and `transpose=`.

### Where each kind of comment is stored

- Header: `Song::comments` with `CommentAnchor::Header(key)` (before that
  header line) or `HeaderEnd` (after the last header line). Before the
  first `##` block, a comment group a blank line separates from the block
  ends the header; a group right above the block belongs to the block.
- Notes: `Note::written` (a boxed `Written`: the kept spelling and the
  `Comments` with the full lines before the note and its trailing comment).
  Deleting the note deletes them; a paste drops the comments and keeps the
  spelling; echo copies carry neither.
- Tracks, sections, lanes: a `comments` field on `Track`, `Section` and
  `Automation` (lines before the `##` line and a trailing comment on it).
  Automation points: `Automation::point_comments`, by tick.
- Instruments and tempo changes: `Song::comments` with
  `CommentAnchor::Instrument(id)` and `Tempo(tick)`. One whose instrument or
  tempo change is gone is written at the end of the file.
- Before an unknown block: the first lines of its `extra_blocks` entry
  (its body was already verbatim). End of the file: `CommentAnchor::End`.
- The writer's own `# SCORE v2`, `# Columns:` and `# Positions are 1-based`
  lines are dropped on reading and written once.

### Decisions where the brief was open

- **Db or C# in C major: C#.** The major family spells C C# D Eb E F F# G
  Ab A Bb B (V/ii's C# is commoner than the Neapolitan Db); the minor
  family (in A) A Bb B C C# D D# E F F# G G#, so G minor gives F#, C#, B and
  E natural and the Neapolitan Ab. Modes follow their family; blues writes
  its flat fifth as a flat. Text that is not a key spells with sharps.
- **The spelling is a field** (`Note::written`), not an effect attribute:
  an attribute would have shown in the effect menus, the checker's unknown
  effects and every `effects` loop. It is ignored once the note's pitch
  differs from the pitch it named, so no edit site had to clear it.
- **Volume mapping.** The device sends CC 7 = `vol=` x lane (both as
  factors, x 100), so the export does too; "a lane with a point at tick 0
  wins" therefore holds in the sense that there is one CC 7 at tick 0, the
  lane's start level scaled by `vol=` (as on the device). Lanes used to be
  exported as lane x 1.27 (100 -> 127) regardless of `vol=`; a song whose
  lanes are at 100 now exports CC 7 = 100 at `vol=100`.
- **Channels, programs and banks come from the device routing**, so the
  export moved to `engine::export` (the score crate cannot see the routes);
  `score::midi::export_midi` stays as a plain export from the song alone
  for the score crate's tests. Consequences: tracks that asked for the
  same channel get separate ones as on the device, chip noise tracks go to
  channel 10 on the drum ladder, `cut=` shortens note-offs.
- **Pitch bend range in the file**: per channel, the largest `slide=` it
  needs (at least 2, at most 12 semitones), not the Setup tab's bend range
  the device uses, so a written `slide=+5` reaches its pitch in any player.
  The glide takes the chip's 0.12 s in eight steps, back to the centre at
  the note-off.
- **Bank select on a swap** to a SoundFont sound of another bank is in the
  export only; the device output still changes only the program on a swap.
- **Redundant program changes** at back-to-back swapped sections are
  merged (one change per tick, only when the sound changes).
- **Save as `.mid`** in the app and MCP `file_save` with a `.mid` path
  write a MIDI file and leave the song's own path and unsaved state alone
  (a MIDI file cannot hold the whole song).
- **`Key::name`** names keys with the tonic a key signature uses (Bb major,
  Eb minor, F# major, C# minor), so Detect key writes `key: Bb major`
  instead of `A# major` and the song spells with flats.
- **Muted tracks** are still exported (as before); arpeggios are not
  stepped into the file (the device steps them; a later wave could).
- **TEMPO and AUTOMATION keep unknown keys** on a round trip
  (`Song::tempo_attrs`, `Automation::attrs`), like TRACK and SECTION; an
  AUTOMATION line with an unknown `k=v` used to be a parse error and now
  parses with a warning (additive). A tick-0 TEMPO line with unknown keys
  is written back as a `## TEMPO 001:01.00` line beside the header tempo.
- The checker's own position format (two decimals) is unchanged.
- A new example, `examples/g-minor-subject.score`, shows flats, sharps for
  raised degrees, comments, `program=Oboe` and a slide; two corpus files
  in `tests/scores/` cover spellings and comments (byte for byte) and
  program names with kept TEMPO/AUTOMATION keys.

### What the brief got wrong

- "A lane with a point at tick 0 wins over the track value": on the device
  the lane scales the track value; the export follows the device.
- The midi-score skill (`~/.claude/skills/midi-score`) and the corpus never
  depended on CC 65 / CC 5, and the import never read them, so there was
  nothing to keep reading.
- `chips.md`'s "GM tracks ignore chip effects except `cut`" was true of the
  app's SoundFont and still is; it was the export and the device that did
  more. The text now says both.
- The AUTOMATION line rejected unknown tokens with an error rather than
  passing them silently.

### Checks

- `cargo test --workspace`: 306 passed, 0 failed. `cargo clippy --workspace
  --all-targets -- -D warnings`: clean. `cargo build --release -p
  retromusiclab`: ok. Android `cargo check` and `cargo clippy -D warnings`
  for `aarch64-linux-android`: clean.
- Old files sound the same: the five demos (`--demo`), the five example
  demo files, `dpcm-kit`, `midi-device`, `song-building`, the fugue and
  apex-overdrive render byte-identical WAVs before and after.
- Carlos's 13 songs in `~/Music` (read only): the same `--check` verdict
  and warning counts before and after; the only text differences are note
  spellings (the checker now shows the names as written: `Eb5` in
  apex-overdrive, `Ab2` in the fugue). `--save` twice is a fixed point for
  all 13. The fugue keeps its note names line for line and its three
  `# Subject` lines.
- Screenshots at 1280x800 and at `--scale 2 --size 1056x660` of the new
  example: layouts unchanged.
- No new dependency, so `snap/snapcraft.yaml` is unchanged; the snap build
  was not run.
- Rule slip: while testing the wrapper's snap warning I ran it once with
  the snap as the only candidate (`--check` on a missing `/tmp` file). The
  snap printed its file-not-found error; nothing else.

### What to try

Desktop:
1. `retromusiclab ~/Music/fugue-in-g-minor.score --save /tmp/f.score` and
   compare with the original: same note names, the `# Subject` lines kept.
2. `retromusiclab ~/Music/fugue-in-g-minor.score --export-midi /tmp/f.mid`
   (or `--save /tmp/f.mid`) and open it in another player: each track
   panned and balanced as in the app, key signature G minor.
3. Open `skills/retromusiclab-score/examples/g-minor-subject.score`, zoom
   the roll in until notes show names: `Bb4`, `Eb5`, `F#4`; hover a note:
   the tooltip spells it the same way. Set the key to C major in the Song
   tab and draw a black key: it reads `C#`, `Eb`, `F#`, `Ab`, `Bb`.
4. Assist > Detect key on a song in B flat: the header now says `Bb major`.
5. File > Export > MIDI file on `neon-hearts-gm.score`: the lead's sound
   swap is a program change at bar 1 and back at bar 13.
6. Save as `x.mid` from the Save dialog: a MIDI file is written, the title
   still shows the song's own file.
7. With a hardware synth as the output nothing should sound different.

Tablet: the same song opens with the same names on the roll and the
keyboard strip; pads in chord and scale mode show flats in flat keys.
