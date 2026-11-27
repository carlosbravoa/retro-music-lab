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

Run 2026-11-26, unattended, on `main`.

### Commits

1. `4777dc3` keys: thirteen scales, minor with its raised sixth and seventh, a key per section, a readable key check (items 1-7)
2. `95e660d` docs: keys and scales, section keys and the key check in the manual, README, MCP docs and F1 list
3. `c846c17` play order: a ## PLAY line in the format, and one map for repeats and the order (items 8, 9)
4. `9143910` app: the roll shows the song as it plays, the Order row, loops, seeks and recording per pass, play_set over MCP (items 10-13)
5. `b59f2f4` docs: the play order in the manual (with docs/img/order.png), README and MCP docs (item 14)
6. this report

Part 1 was committed before Part 2 was started in the tree (a first draft
of the PLAY parser was set aside and re-applied after commit 2). Commit 3
was built, tested and clippy-checked on its own with the app and MCP
changes stashed. The F1 list's key entries went into commit 1 with the
rest of `ui.rs`, not into commit 2 as its subject says. The commits carry
the two trailer lines of `product-round.md` (Fable 5.2), as the earlier
waves did; the session that ran this wave was Opus 5.5.

### Decisions where the brief was open

- **Unplayed sections are drawn after the end**, not behind a
  Written / Played switch: after the played song a grey end line, then
  every written stretch the order leaves out (a section, or bars between
  sections), in written order, veiled, with the section name on a grey
  header and "not played" by the end line. Their notes are the written
  ones (normal colour under the veil), so they are clicked, dragged and
  added to as anywhere else; the pattern grid always shows written bars.
  A click on the header past the end does not seek (status line says
  why). One switch fewer on the tablet's crowded roll header was the
  deciding point.
- **What each `RepeatMap` caller asks for** (the map is now a list of
  `Segment`s: written range, played start, pass / passes of its section,
  the entry's transpose, section, entry, played or not):
  | caller | asks for |
  |---|---|
  | `played_song` (so `Playable`, the sequencer, the MIDI device, WAV / audio / stems, MIDI export, NSF, render length, `song_info`) | without an order: unchanged (`copies`, `to_played` of section ends); with one: every played segment |
  | roll: notes, tempo flags, section key shading, marquee | all copies (`copies_in`, with the pass's transpose for the notes) |
  | roll: `x_of` (out-of-key outline, note names, snap marks, lanes, reveal) | the first (`to_played`) |
  | roll: `tick_at` / `note_at` / AddNote | the written tick under the pointer (`to_source`), and the pass's transpose taken out of the pitch |
  | transport position, `play_pos`, recording (`add_to_take`, pending notes), pad repeat tempo | `to_source` of the played tick |
  | transport pass text | the segment at the played tick (`segment_at`) |
  | `seek_src`, `seek_reveal`, MCP `transport_locate`, step entry's advance | the copy in the pass the playhead is in, else the first at or after it, else the first; none for an unplayed bar (`to_played_near`) |
  | loops (`apply_loop`, section select, MCP `transport_play` / `transport_loop`) | without an order as before (both ends `to_played`); with one the pass at or after the playhead, running on through segments that follow it in both timelines (`loop_range`); no custom loop = the whole played song |
  | Play from here (Order row) | the entry's first played segment |
- **The roll's loop bar** is now drawn from the loop actually sent to the
  transport (played ticks), so a loop in the third chorus shows there.
- **Bars outside every section when the first entry is added**: they get
  a section of their own ("Bars 5-8"), and a second section with an
  existing name is renamed ("Chorus (2)"), so nothing changes in what
  plays; the status line says what was added or renamed.
- **Names**: entries refer to the first section with that name; a rename
  follows into the order; removing a section marker or deleting its bars
  drops its entries. `Verse-2` is matched whole when a section has that
  name, else it is Verse down two; the writer quotes such names. Unknown
  names stay in the file (round trip), shown with `?` in the Order row.
- **The played song of an order**: one section per pass (later passes
  "Chorus 2", "Chorus 3" — also what Unroll writes), its `transpose=` plus
  the entry's (clamped to ±48), its key and sound swaps. Where the order
  jumps, the tempo is set to the written tempo there and every lane gets a
  point with its written level at the jump (and at the end of the segment
  before), so nothing slides across a jump. In-place repeats keep their
  old behaviour exactly.
- **Section `key=` names the written key** (the brief's rule): the checker,
  Snap key, spelling and chords use it on the written pitches; the MIDI
  export's signature at the section is the sounding key (transposed by
  the pass's whole transpose), and back to the song's after it. A
  transposed pass of a section without `key=` writes no signature change,
  so old files export the same bytes.
- **Minor and the generators**: `Key::snap` now keeps F# and G# in A
  minor, which would have changed the demos' melodies; the demo generator
  and chord building use the strict scale (`snap_scale`), and Vary's
  diatonic steps step from the nearest scale note, so every demo renders
  the same.
- **Spelling of the new scales**: locrian spells like the blues (flat
  fifth as a flat), chromatic and major pentatonic like major.
  `Key::name` writes "major pentatonic" / "minor pentatonic" (the old
  word order still parses).
- **Key signatures of the scales**: modes take the parent major's (written
  as a major key), the minors, minor pentatonic and blues the minor's,
  major pentatonic and chromatic the tonic's major.
- **Detect key** writes the key only when the song has none; otherwise it
  offers Use / Keep in the Harmony row (also for major and minor keys the
  user typed), and the status line says the song's key is kept.
- **Key picker**: the transport's key is a button showing the key at the
  playhead (◆ for a section's own); it opens the song key's tonic and
  scale menus (submenus, so they work inside the popup on touch), the
  notes as text, a field to type any key, No key, and under the playhead's
  section that section's picker with Same as the song. Unparsed text is
  shown dimmed and kept.
- **Checker grouping**: one warning per track and section (per track when
  the song has no sections, as before), four notes named, `... (--check
  --all lists every one)`; `Finding::full` holds the complete text for
  `--check --all` and MCP `song_check { all: true }`.
- **MCP**: a `play_set` tool (a PLAY body, or empty to remove), rather
  than only `song_replace`; `song_info` has `play`, `played_bars`,
  `played_seconds`; the transport tools answer with `played_bar`,
  `section`, `pass`, `passes`, `transpose`, or `played: false`.
  `sections_set` now keeps a kept section's key, transpose and sounds (it
  used to drop them).
- `RML_ROLL_ZOOM=<points per beat>` sets the roll's zoom for screenshots
  (used for `docs/img/order.png`).

### What the brief got wrong

- "The fugue with `key=` on its three modulating sections: fewer than ten
  out-of-key notes remain". The fugue's sections do not follow its
  modulations (Middle entries 11-15 holds both B flat major and C minor;
  Final entries 19-22 D minor and G minor), and with three section keys 23
  notes remain, all real chromatic notes (below). Fewer than ten would
  need about six keys, including the exposition's answer in D minor.
- "Recording into a later pass ... tempo changes, automation lanes ...
  section keys, and wave P's reverb tail": all of these needed nothing of
  their own once `played_song` writes the order out, except the jumps
  (tempo and lane levels set again where the order jumps).
- "a `## KEY` block": not needed, `key=` on SECTION lines covers it (as
  the brief says).
- The arranging tutorial's step said "Arrows move a section earlier or
  later"; it now names the `bars < >` and Play again.

### The fugue key-check probe (scratch copy, `~/Music` untouched)

- Before the wave: 133 notes outside G minor (5 warnings, four named per
  track).
- `minor` taking its raised sixth and seventh, nothing else changed: 60
  notes (18 warnings, now grouped per track and section).
- With `key="Bb major"` on bars 11-12, `key="C minor"` on 13-15 and
  `key="D minor"` on 19-20 (the two sections split there): 23 notes,
  every one a real chromatic note:
  - the answer's C# in D minor (bars 3-4): oboe C#5; violin C#5 x3;
    harpsichord C#4 x4; and the oboe's B4 at 004:04.25 (D melodic minor);
  - episode 1: B4 at 008:02.75 (oboe, harpsichord), V of C minor;
  - episode 2, the dominant of D: C#5 018:04.00 (oboe), C#6 017:03.00
    (violin), C#3 017:04.75 (cello), C#4 017:03.00 and 018:04.00
    (harpsichord);
  - coda: the Neapolitan Ab (Ab5, Ab4 at 023:03.00), B natural of the
    dominant (B4, B3 at 023:03.50) and the Picardy third (B4 025:01.00,
    harpsichord B3 025:01.18, B4 025:01.36).
- With a fourth key, `key="D minor"` on the answer (bars 3-4): 14 notes
  remain (the episodes and the coda).

### Checks

- `cargo test --workspace`: 370 passed, 0 failed (`--nocapture` showed the
  SoundFont render test ran, not skipped). `cargo clippy --workspace
  --all-targets -- -D warnings`: clean. `cargo build --release -p
  retromusiclab`: ok. Android `cargo check` and `cargo clippy -D warnings`
  for `aarch64-linux-android`: clean. No new dependency; the snap was not
  built.
- The real settings file `~/.config/retromusiclab/settings` kept its
  modification time (2026-11-26 21:01:57) through every test and run; the
  new app tests call `state_tests::scratch_config()` first and every
  launch had a scratch `XDG_CONFIG_HOME` and `SDL_AUDIODRIVER=dummy`.
- Old files sound the same: the binary from before the wave and the one
  after the last commit, on the five demos, the ten example scores that
  existed, the eight corpus files and the 13 songs in `~/Music`: every
  WAV's samples identical (36), every NSF identical (36), every MIDI
  export identical (35) except `examples/g-minor-subject.score`, whose
  Answer section now says `key="D minor"` on purpose (the export changes
  the key signature there). `--save` of all 31 files is byte-identical to
  the old binary's. A copy of `apex-overdrive` with `repeat=2` and
  `repeat=3` added renders the same samples and MIDI with both binaries
  (the in-place repeat path).
- The intended exception: `--check` output differs for the songs with a
  minor key (the raised sixth and seventh are in key now, and the notes
  are grouped per section): apex-overdrive 57 -> 7 out-of-key notes,
  coastline-sprint 231 -> 4, coastline-sprint-v1-lean 207 -> 0,
  concerto-four-harpsichords 1227 -> 608, concerto-four-violins 902 ->
  430, concerto-power-metal 1273 -> 595, downhill-burning 117 -> 0, the
  fugue 133 -> 60, neon-hearts-gm 9 -> 0, night-chicane 140 -> 96,
  vivaldi-concerto-a-minor 784 -> 136, `tests/scores/spellings-and-
  comments` 1 -> 0. Snap key changes the same way; the audio does not.
- Tests added: each scale's pitch classes and names, the forgiven
  spellings, `minor` with F# and G# (and chords staying natural), Snap key
  in E blues (Bb stays, F to E, F# to G), pentatonic steps and pads,
  chromatic; signatures of the modes and a transposed key; the checker's
  grouping, `--all`, a section key that is no key; a corpus file with
  section keys byte for byte and its MIDI key signature changes; section
  key UI (picker, Same as the song, Snap key in a section, Modulate to
  setting key=, Detect key offering); `A B A+2 B x2` against its
  written-out twin (playable events, MIDI bytes, NSF bytes, Unroll, and
  the rendered samples with a SoundFont pad and reverb); the map both
  ways, seeks near a pass, loops in the third B, unplayed stretches;
  tempo and lane jumps; a file without PLAY maps as before; recording in
  a later pass; the transport text (`B 3/3`, `A 2/2 +2`); a click, a drag
  and an added note on a transposed ghost pass through egui pointer
  events; Play again, entry edits, rename, Use the written order,
  `play_set`, the transport tools' pass answer, the checker's PLAY error
  and info; a corpus file with PLAY, quoted names, `+2 x2`, a name ending
  in digits, two PLAY lines and section keys, byte for byte.
- Screenshots (looked at): `tests/scores/scales-and-section-keys.score`
  and `examples/play-order.score` at 1280x800 and at `--scale 2 --size
  1056x660`, also with a section selected (Sections, its controls and the
  Order row take three rows on the tablet; the roll keeps about eleven
  rows); a seven-bar order with a section left out for
  `docs/img/order.png`. The key picker's popup itself could not be opened
  from the command line, so it was not screenshotted.

### Left out

- The Android README (the product round forbids touching the Android
  repo); the manual has the touch behaviour (tap an entry for its menu,
  drag to reorder is desktop only).
- Shading a transposed pass in its transposed key (the shading follows
  section keys, not a pass's transpose).
- Comments between two PLAY lines: the comments before the first line and
  its trailing comment are kept; a trailing comment on a later PLAY line
  is dropped on save.
- The velocity lane shows the first pass's notes only.

### What to try

Desktop:
1. Open `skills/retromusiclab-score/examples/play-order.score`: the Order
   row reads Intro Verse Chorus Verse Chorus Break Chorus+2. Zoom the roll
   out (Ctrl+wheel): later passes are ghosted with `Verse 2/2`, `Chorus
   3/3 +2`; the last chorus is drawn a tone up.
2. Press play: the transport shows `Chorus 1/3`, then `Verse 2/2`... The
   Break plays in D dorian (the key button shows `D dorian ◆`).
3. In the last chorus (`Chorus 3/3 +2`) drag a ghost note up a row: the
   written chorus note moves a semitone, every pass with it.
4. Select Chorus while the playhead is in its third pass: the loop covers
   that pass. Record a few notes there: they land in bars 7-10.
5. Tap the Chorus+2 chip: Transpose +1, Times +, Move left; Ctrl+Z each.
   Drag a chip onto another to move it.
6. Select the Break and press Play again: it is added after the chip you
   last picked. Use the written order: the song plays bars 1-12 again.
7. Unroll: 24 real bars, sections Chorus, Chorus 2, Chorus 3.
8. File > Export > MIDI file and Audio…: the exports play the order.
9. The key button: pick E, then blues: the notes `E G A Bb B D` show under
   the menus; Snap key on, click an F in the roll: it lands on E.
10. `retromusiclab ~/Music/fugue-in-g-minor.score --check --all`: every
    out-of-key note, grouped per track and section (60 now, none of the
    F# leading tones).
11. Sections > Key… on a section: Key of this section > Bb major; the chip
    reads `· Bb major`, its bars are shaded in B flat, Bb and Eb are named
    as flats there.

Tablet: the key button opens the same menus (finger-sized rows); tap an
Order chip for its menu; Play again is in the selected section's row;
the Order row wraps under the sections.
