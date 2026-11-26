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
