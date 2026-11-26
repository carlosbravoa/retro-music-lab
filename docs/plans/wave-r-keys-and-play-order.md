# Wave R: more scales, keys that change, and a play order for sections

Written 2026-11-26. Ground rules: `docs/plans/product-round.md`. Waves O
to Q are done; wave O made note spelling key-aware and listed the known
keys per block for the checker.

## Why

Two things make the app misjudge real music, and one makes songs longer
than they are.

- The key is major or minor and one per song. Snap key, the scale shading
  and the checker then call a blues third, a Dorian sixth, a raised
  leading tone or a whole modulated section "wrong". The fugue's check
  listed 133 notes outside G minor and none was a mistake
  (`docs/format-report-fugue.md`, section 2).
- A section can repeat only in place. A chorus that comes back later is
  written twice, and its two copies drift apart when one is edited. The
  racing track wrote 16 bars twice for a last chorus a tone up (the
  report's addendum).

## Part 1: scales and keys

1. **Scales.** `crates/engine/src/theory.rs` (`Key`, `Mode`) learns:
   major, minor, harmonic minor, melodic minor, dorian, phrygian, lydian,
   mixolydian, locrian, major pentatonic, minor pentatonic, blues, and
   chromatic (no key constraint, but a tonic for spelling and chords).
   `key: D dorian`, `key: A minor pentatonic`, `key: E blues` parse, with
   the common spellings forgiven (`Dm`, `D min`, `F# maj`). Unparsed text
   is kept as it is and treated as no key, as today.

2. **Minor means all three minors** for judging notes: in `A minor` the
   natural scale plus F# and G# are in key for the checker, for the
   out-of-key outline and for Snap key (a played G# stays). The scale
   shading draws the natural notes as today and the raised sixth and
   seventh fainter. `harmonic minor` and `melodic minor` named explicitly
   mean exactly that scale. Chords, the Scale and Chords pad banks and
   Assist keep using the natural minor triads, with V major available in
   the progression parser as it is today.

3. **Everything that uses the key uses the scale**: Snap key, the roll's
   shading, the pads' Scale bank (five or six pads for pentatonic and
   blues, the rest octaves), chord mode (a triad built from scale tones
   two steps apart; for pentatonic, blues and chromatic use the parent
   major or minor), Vary's diatonic steps, Modulate, the counter-line,
   Detect key (still major or minor, but it must not overwrite a mode the
   user chose without asking: Detect offers its answer).

4. **Key picker.** The transport's key control becomes a tonic menu and a
   scale menu (grouped: common, modes, pentatonic and blues, none), with
   the scale's notes shown as text under it. Fits the tablet's two-row
   transport.

5. **Keys that change.** `key="Bb major"` on a SECTION line: inside the
   section that key is the key for the checker, Snap key, shading, the
   pads, chord mode, the chord display and the spelling of note names.
   In the app: the section menu's Key… gets *Key of this section* (the
   picker, and "same as the song"); the section strip shows the key on
   the section's chip, and the transport's key control shows the key at
   the playhead with a mark when it is a section's.
   - With `transpose=` on the same section: the written notes are judged
     against the section key before transposing when there is a `key=`;
     write the rule in the format spec with an example (a last chorus:
     `transpose=+2` alone is enough and nothing is flagged).
   - Modulate to… on a section sets its `key=` when the target differs
     from the song key.

6. **The key check is readable.** The checker groups out-of-key notes per
   track and section, and `--check --all` prints every one (today four
   per track). The Check song tab's Go to still selects them.

7. **MIDI export.** The key signature (wave O) for a mode is the one of
   its parent major (D dorian: no sharps), and a section with a key
   writes a key signature change at its start, for each pass.

## Part 2: the play order

8. **Format.** A song may say in which order its sections play:

   ```
   ## PLAY  Intro  Verse  Chorus  Verse  Chorus  Break  Chorus+2
   ```

   Names are section names (quoted when they have spaces: `"Verse 1"`),
   `+n` / `-n` after a name plays that pass transposed by n semitones on
   top of the section's own `transpose=` (drums excluded, as for
   sections), and `xN` after a name (`Chorus x2`, `Chorus+2 x2`) plays it
   N times there. A section's own `repeat=` still applies each time it is
   played. With a PLAY line the song is exactly that sequence: bars
   outside every section, and sections not named, do not play (the
   checker lists them as info). Without one, the song plays from bar 1 to
   the end with in-place repeats, as today. A name that matches no
   section is a checker error and that entry is skipped. Several PLAY
   lines join in order, so a long song wraps. The writer keeps the block
   after the SECTION lines.

9. **Engine.** `crates/engine/src/arrange.rs` has `RepeatMap` (source
   ticks to played ticks, `to_played`, `copies`, `to_source`, `repeats`)
   and `played_song`. Generalise it to a list of played segments, each a
   source range, its played start, its pass number and its transpose, so
   one map serves in-place repeats and the play order. Everything that
   plays or exports goes through it: the sequencer and `Playable`, the
   MIDI, WAV, audio and NSF exports, the MIDI device output, loops and
   seeks, the transport's position text, recording into a later pass
   (notes land in the written bars), tempo changes, automation lanes,
   section sound swaps, section keys, and wave P's reverb tail at the
   end. `to_played` of a source tick can now have several answers far
   apart: audit each caller for which one it wants (the first, the one at
   or after the playhead, all).

10. **The roll shows the song as it plays.** Today a repeated section's
    later passes are ghosted copies after it, and editing a ghost edits
    the written note. Keep that model for the play order: the time axis
    is the played song, the first time a section appears its notes are
    the written ones, every later appearance is ghosted with a badge
    (`Chorus 3/3 +2`) and edits the written notes (shown at the pass's
    transpose, written without it). Sections that are not in the order
    are still reachable: decide between showing them after the end,
    dimmed and marked "not played", and a *Written* / *Played* switch in
    the roll header. They must stay editable and visible in the pattern
    grid.

11. **The Sections strip gets the order.** Under the sections, an Order
    row: one chip per entry in play order. Tap a section, then *Play
    again…* adds an entry after the selected one (or at the end); an
    entry's menu has transpose (±1, ±12, a number), times, move left and
    right, remove; drag reorders on the desktop. *Use the written order*
    removes the PLAY line. *Unroll* (existing) writes the whole played
    song out as real bars and drops the order. The existing `< >` on a
    section, which moves its bars, stays and is labelled so the two are
    not confused. The first entry added creates the order from the
    sections as they stand, so nothing changes in what plays until the
    user changes it.

12. **Assist and Vary** take a bar range of written bars as today. Fill in
    "before the next section" uses the next section in the written song.

13. **MCP.** `song_info` reports the play order and the played length; a
    tool sets it (or `song.replace` of the block is enough, your choice);
    transport tools take written bars and say which pass they started.
    Docs in `docs/mcp-tools.md` and the skill.

14. **Docs.** The format spec (three copies) with the racing-track
    example, an example score `play-order.score` (intro, verse, chorus,
    verse, chorus, break, chorus up a tone, with a section in D dorian),
    the manual's Arranging section with a new picture
    `docs/img/order.png`, the arranging tutorial if a step now reads
    wrong, the F1 list, the README.

## Tests

- Each scale's pitch classes; `minor` accepts raised 6 and 7; Snap key in
  E blues keeps Bb (the blue note) and moves F to E or G as the scale
  says.
- The fugue with `key=` on its three modulating sections: fewer than ten
  out-of-key notes remain, all real chromatic notes (list them in the
  report; work on a scratch copy, not in `~/Music`).
- PLAY: a song `A B A+2 B x2` renders the same audio as the same song
  written out by hand; the MIDI and NSF exports match their written-out
  twins; Unroll gives that twin.
- A file without PLAY plays exactly as before (render comparison).
- Recording during a later pass lands in the written bars; an edit of a
  ghost note edits the source, with the transpose taken out.
- Seeking and looping inside the third appearance of a section; the
  transport text there.
- The checker: unknown name in PLAY (error), unplayed section (info).
- `tests/scores/`: a file with PLAY, quoted names, `+2 x2` and section
  keys round trips.

## Not in this wave

Time-signature changes (wave S), phrases placed by reference inside a
track, linked clips, tempo ramps.

## Report
