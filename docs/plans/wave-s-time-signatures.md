# Wave S: time-signature changes and a pickup bar

Written 2026-11-26. Ground rules: `docs/plans/product-round.md`. Waves O
to R are done; wave R generalised `RepeatMap` to played segments, which
this wave's bar math feeds.

## Why

The time signature is one per song (`Song::time_sig`, and
`Song::ticks_per_bar` assumes every bar is the same length). A bar of 2/4
before a chorus, a 6/8 bridge, or a song that starts on an upbeat cannot
be written: `000:04.00` is an error and there is nothing to put in its
place.

## What to build

1. **Format.** `## TIME <bar> <num>/<den>`: from that written bar on, bars
   have that signature, until the next TIME line. The header's
   `time_signature:` is the signature of bar 1. A change is always at a
   bar line. Beats in note positions stay quarter notes, as the spec
   says, so `6/8` has beats `01.00` to `03.50`. A position past the end
   of its bar is a parse error naming the bar's signature, where today's
   parser has a rule for it keep that rule.

   A pickup is a short first bar: `time_signature: 1/4` with `## TIME 2
   4/4` is a one-beat upbeat. Song tab: *Pickup…* (beats) inserts or
   resizes that first bar and shifts everything after it; the roll
   labels it as bar 1 like any other (no bar 0).

2. **Bar math in one place.** `crates/score/src/model.rs` gets a bar map
   built from the TIME lines: `tick_of_bar`, `bar_beat`, `tick_at`,
   `length_bars`, the signature at a bar and at a tick, the bar's length.
   `ticks_per_bar()` goes away or becomes private; there are about sixty
   uses of `time_sig` and `ticks_per_bar` across `app` and `crates`
   (`grep -rn 'time_sig\|ticks_per_bar'`), and each one is decided, not
   patched: is it asking about a particular bar (use the map) or about
   "the" signature (which bar's?). List the non-obvious ones in the
   report.

3. **Everything that counts bars follows the map:** the parser and
   writer, sections (bar ranges), `insert_bars` / `delete_bars` /
   `duplicate_bars` (the bars keep their signatures and move with their
   TIME lines), wave R's played segments and the PLAY order, the roll's
   bar and beat lines and bar numbers, the pattern grid's rows per bar,
   the transport's position, Home / End, Follow, paste at the playhead's
   bar, Ctrl+D "one phrase later", the loop range, Assist's bar range,
   the checker, tempo flags, automation positions.

4. **The click and the count-in** accent each bar's first beat and click
   the signature's own beat (eighths in 6/8 grouped in threes with a
   lighter accent on the fourth eighth; say what you chose for 5/4 and
   7/8). The count-in is one bar of the signature at the record point.

5. **Assist.** Drum patterns, fills, bass and comp styles are written for
   4/4. In another signature: if the generators already adapt to the
   song's signature today, keep that per bar; where they do not, give
   3/4 and 6/8 a proper pattern for each drum style and fall back to
   truncating or extending the 4/4 pattern for the rest, with a status
   line that says so. Swing applies as today.

6. **UI.** Right-click (long-press) a bar number: *Time signature change
   here…* (numerator 1 to 16, denominator 2, 4, 8, 16) beside Tempo
   change here; a flag in the bar header with the signature; the Song tab
   lists the changes under the tempo changes (go to, edit, remove). The
   transport's time signature shows the one at the playhead; editing it
   there changes the signature in force at the playhead (the header's or
   the last TIME line before it) and says so. Changing a signature
   re-bars the music after it (notes keep their ticks, bar lines move);
   sections after the change keep their start and end ticks when those
   still fall on bar lines, otherwise the checker warns that the section
   no longer starts on a bar. Each change is one undo step.

7. **MIDI.** The export writes a time signature meta event at every
   change (for each played pass); the import turns the file's time
   signature events into TIME lines (today it keeps the first: check, and
   make a multi-signature MIDI file import with its bars right).

8. **NSF, WAV and the other exports** play ticks and should not care;
   prove it with a render of a song with changes against the same notes
   written in one signature.

9. **MCP.** `song_info` lists the changes; positions in every tool stay
   `bar:beat` of written bars. Docs.

10. **Docs.** The format spec (three copies; remove "The time signature
    stays one per song" from the manual's Building a song section), an
    example score with a pickup, a 2/4 bar and a 6/8 section, the manual
    with a picture, the F1 list, `docs/plans/next-round.md` loses its
    "Time-signature changes" line, and SCOPE.md's status paragraph gets
    the dated line for this round if wave Q did not write one for it.

## Tests

- The bar map: ticks to bar:beat and back for every bar of a song with
  three changes; a change on bar 1 equals the header.
- A file without TIME lines parses, writes and renders exactly as before.
- Insert, delete and duplicate bars across a change.
- A section and a PLAY entry spanning a change play the right length.
- The click's accents in 3/4 and 6/8 (the offline render has them when
  the metronome is rendered, or test the click schedule directly).
- A MIDI file with 4/4, 3/4, 4/4 imports and exports with the same bar
  lines.
- Roll and grid screenshots of the example at both sizes, looked at.
- `tests/scores/` gets a file with TIME lines and a pickup.

## Not in this wave

Tempo ramps, tuplet entry tools, beaming or notation, per-track
signatures (polymetre).

## Report
