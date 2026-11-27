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

Run 2026-11-26, unattended, on `main`.

### Commits

1. `7f7a1db` score: a bar map with ## TIME lines and a pickup bar (items 1, 2)
2. `1a7fa17` engine: bar edits, the played song, the click, Assist and MIDI follow the bar map (items 3-5, 7, 8)
3. `c8e70b4` app: time signature changes in the roll, grid, transport and Song tab; every bar count on the bar map (items 3, 6, 9)
4. `4781a96` docs: time signatures and the pickup in the manual (with docs/img/time-signatures.png), README, MCP docs, an example score (item 10)
5. this report

Commit 1 kept `Song::ticks_per_bar()` (bar 1's length) so every caller
still built and behaved as before; commit 3 removed it once the last
caller had moved. Each commit was built, tested, clippy-checked and
compared against the baseline renders before it was made. The commits
carry the two trailer lines of `product-round.md` (Fable 5.2), as the
earlier waves did; the session that ran this wave was Opus 5.5.

### Decisions where the brief was open

- **The bar map** lives on `Song`: `time_sig` stays bar 1's and
  `time_changes` holds the `## TIME` lines (bar 2 or later, sorted, one
  per bar, each keeping its comments and unknown attributes). Every bar
  question goes through `run_of_bar` / `run_at` (no allocation, so the
  audio thread may call them): `tick_of_bar`, `bar_at`, `bar_start`,
  `bar_beat`, `tick_at`, `length_bars`, `sig_at_bar`, `sig_at`,
  `bar_ticks`, `bars_ticks`, `bar_lines`, `is_bar_line`, `nearest_bar`,
  `click_at_or_after`. Edits: `set_time_sig_at`, `remove_time_sig_at`,
  `splice_bars` (insert / delete bars with their signatures) and
  `set_time_map_from_ticks` (MIDI import, the played song).
- **TIME lines are read before the notes** (a pre-scan), so a TIME line
  written after the tracks means the same. One on bar 1 is the header's
  signature (the writer puts it in the header). The writer puts TIME
  lines after the PLAY lines, before the TEMPO lines.
- **A position past the end of its bar**: today's parser has no rule (a
  beat past the bar runs on into the next bars), so a file without TIME
  lines keeps that; with TIME lines it is an error naming the bar and its
  signature (`position '002:04.00' is past the end of bar 2: the bar is
  3/4, its beats (quarter notes) run from 01.00 to before 04.00`).
- **The click** (three accents: bar 1760 Hz, group 1397 Hz, beat 1175 Hz,
  louder to softer): x/4 clicks quarters, 5/4 as 3+2, 7/4 as 4+3; x/8
  clicks eighths, 6/8, 9/8 and 12/8 in threes (the fourth eighth of 6/8 is
  the lighter accent), 7/8 as 2+2+3, 5/8 as 3+2, other x/8 in twos; x/16
  the same rule on sixteenths; x/2 clicks halves. 4/4 clicks exactly as
  before. The count-in is one bar of the signature at the playhead, in
  its own clicks; the stop tail is the last bar's length.
- **Assist**: the drum generators did not adapt (they wrote 16 sixteenths
  into any bar, running into the next). Each of the seven styles now has
  its own 3/4 pattern (a waltz feel: kick on one, snare on two and three)
  and 6/8 pattern (two dotted quarters, the backbeat on the fourth eighth,
  hats on the eighths); every other signature takes the 4/4 pattern cut
  at the bar's end or run on cyclically, and the status line (and MCP
  `assist_drums`' `note`) says which signatures were fitted. Fills put
  the fill in the second half of any bar (4/4 fills are the same notes as
  before). Chords, bass and comp already followed the chord's length;
  `parse_progression` now gives each chord its own bar's length (it used
  bar 1's). Swing is each style's, as before.
- **Sections when a signature changes**: sections are bar ranges in the
  file and the model, so a section cannot start off a bar line. A section
  that starts or ends after the change keeps its tick when it is still a
  bar line (its bar numbers follow); otherwise it moves to the nearest bar
  line and the status line names it ("section Chorus moved to bars 10-13
  (its old start or end is no bar line now)"). Later TIME lines follow
  the same rule (one that would land on or before an earlier change is
  dropped, and said). The notes, tempo changes and lane points keep their
  ticks. See "What the brief got wrong".
- **Inserted bars** continue the signature of the bar before them (at
  bar 1, bar 1's); a TIME line at the insert point moves on with its bar.
  Duplicated bars keep the signatures they copy. A delete takes its TIME
  lines with it and the bar after keeps its signature (a TIME line is
  written there when needed). A delete now also shrinks a section that
  loses some of its bars (it used to keep its old end).
- **The pickup** is bar 1 when it is shorter than bar 2 and bar 2 starts
  a TIME line. Song tab > Pickup… (beats, in quarters of a beat): without
  one it puts a bar of that length in front (everything moves one bar
  on); with one it resizes it, the music moving with the pickup's end so
  the upbeat stays an upbeat (notes that would start before the song are
  dropped); "No pickup" deletes bar 1 and its notes. The pickup's
  signature is n/4, else n/8, else n/16. It must be shorter than the next
  bar.
- **The bar header menu**: the time signature part sits under the tempo
  part of the same right-click / long-press menu (roll and grid), inline
  rather than a separate dialog: a numerator field (1-16), four
  denominator buttons, "Time signature change here" / "Change the
  signature here" / "Remove this time change". On bar 1 it sets the
  song's signature.
- **The flag**: a teal box with the signature, left of the bar line it
  starts at (as the orange tempo flag), left of a tempo flag on the same
  line, drawn at every pass of a repeat or play order. The grid's bar row
  reads `002 4/4` in teal.
- **The transport** shows the signature at the playhead, with ◆ when the
  song has changes; its list gained 9/8 and 2/2. Picking one edits the
  signature in force there (the header's or the last TIME line) and the
  status line names the bar.
- **A MIDI file's time signature event inside a bar** (a file that
  changes metre mid-bar) shortens that bar to end there when the part is
  a whole number of sixteenths, else the change goes to the nearest bar
  line. The first event is bar 1's wherever it is (as the import did).
- **The played song** (repeats, PLAY order) carries the signatures of the
  bars each segment plays, so its sections, the sequencer, the click and
  the MIDI export see every pass in its own metre. Unroll writes those
  TIME lines (without their comments).
- **The checker's summary** names the changes (`1/4, 4/4 at bar 2, 2/4 at
  bar 6, ...`); unknown TIME attributes warn. For a file without TIME
  lines it reads as before.
- **MCP**: no new tool. `song_info` has `time_changes` and `pickup_beats`;
  an agent changes signatures through the song text (`song_replace`).
  Note text given to the note tools is parsed with the song's TIME lines.

### The callers of the old bar math, and what each became

The obvious ones (`tick_of_bar`, `bar_beat`, `length_bars` taking the
song) needed nothing: they now answer per bar. The ones that did
arithmetic with `ticks_per_bar()` or `time_sig`:

| caller | asked | now |
|---|---|---|
| `arrange::shift_from` (insert / delete / duplicate bars) | bars from a tick delta / bar 1's length | ticks and bars shifted separately; `splice_bars` moves the TIME lines |
| `arrange::written_end` (the order's unplayed stretches) | notes' end rounded up to bar 1's length | the bar line after the last note |
| `arrange::played_song` / `played_song_of_order` sections | played tick / bar 1's length | the played song's own bar map (`played_time_map`) |
| `arrange::order_from_sections` | last bar from bar 1's length | `bar_at` of the last note |
| `arrange::reorder_sections` (move a section) | blocks laid out in bar 1's bars | each block brings its bars' signatures |
| `assist::parse_progression` | every chord in a bar of bar 1's length | the chord's own bar |
| `assist::detect_key` | "the first bar" | the first bar, and the first full bar after a pickup |
| `check` summary, loose bars, played bars | `time_sig`, tick / bar 1's length | the changes listed; `bar_at`; the played song's bars |
| `sequencer` click and count-in | every quarter, accent every `quarters_per_bar` | `click_at_or_after` of the played song; the count-in bar's own clicks |
| `sequencer` stop tail | bar 1's length | the last bar's |
| `midi::export_midi_with` | one signature at 0 | one at 0 and one at every change of the (played) song |
| `midi::import_midi` | the first signature only | every event, laid out as TIME lines |
| app `bridge::pass_json` (`played_bar` in the transport tools) | played tick / bar 1's length | the played song's `bar_at` |
| app `bridge::parse_notes` (MCP note text) | header with one signature | the song's TIME lines too |
| app `Clip::from_notes` (copy) | anchor and span in bar 1's bars | the first note's bar line to the bar line after the last |
| app `duplicate_selection` (Ctrl+D, "one phrase later") | span in bar 1's bars | whole bars of their own length from the first note's bar line |
| app `paste_at_end`, `playhead_bar`, roll "Paste here" / "Select all in this bar", bar header menus | tick rounded to bar 1's length | `bar_start` / `bar_at` / the bar's own end |
| app `loop_selection`, the default loop | bar 1's length | the selection's bar lines; at least to bar 2 |
| app record count-in | bar 1's length | the signature at the playhead |
| app roll bar and beat lines, header digits | bars of bar 1's length, quarter beat lines | `drawn_bars` (each written bar where it is drawn, every pass) and `TimeSig::beat_offsets` (dotted quarters in 6/8) |
| app grid `is_bar` | tick multiple of bar 1's length | `is_bar_line` |
| app transport time signature | the header's | the one at the playhead |

### What the brief got wrong

- "where today's parser has a rule for it keep that rule": it has none;
  a beat past the bar's end has always run on into the next bar. That
  stays for files without TIME lines (old files parse the same), and is
  an error with them.
- "otherwise the checker warns that the section no longer starts on a
  bar": a section is a bar range in the file and the model, so after the
  edit it always starts on a bar; there is nothing left for the checker
  to see. The edit moves it to the nearest bar line and says so instead.
- "if the generators already adapt to the song's signature today": the
  drum patterns and fills did not (16 sixteenths in every bar);
  accompaniment adapted only through bar 1's length.
- "about sixty uses": 84 lines matched, about a third of them tests.

### Checks

- `cargo test --workspace`: 394 passed, 0 failed (the SoundFont render
  tests ran). `cargo clippy --workspace --all-targets -- -D warnings`:
  clean. `cargo build --release -p retromusiclab`: ok. Android `cargo
  check` and `cargo clippy -D warnings` for `aarch64-linux-android`:
  clean. No new dependency; the snap was not built.
- The real settings file `~/.config/retromusiclab/settings` kept its
  modification time (2026-11-26 21:01:57) through every test and run;
  the new app tests call `state_tests::scratch_config()` first, every
  launch had a scratch `XDG_CONFIG_HOME` and `SDL_AUDIODRIVER=dummy`.
- Old files are the same: the binary from before the wave and the one
  after each commit, on the five demos, the eleven example scores, the
  ten corpus files and the 13 songs in `~/Music`: the WAV samples (16-bit,
  not normalised; compared by a hash of the data chunk), the MIDI export,
  the NSF, `--save` and `--check` output, 234 files, all identical after
  commits 1, 2 and 3. (One render of `concerto-power-metal` failed once
  for lack of room in /tmp during the third run; rendered again it is
  identical.)
- Tests added: the bar map both ways in every bar of a song with three
  changes, a change on bar 1 is the header, a song without TIME lines
  counts as before, the click accents of 4/4, 3/4, 6/8, 5/4, 7/8 and 12/8,
  re-barring after a change, splicing bars, a map from ticks with a
  change inside a bar; TIME lines after the tracks, the parse errors, a
  newer attribute kept; the corpus file byte for byte; a 4/4 3/4 4/4 MIDI
  file round trip with its bar lines; insert, delete and duplicate across
  a change; a section with `repeat=2` and a PLAY entry spanning a change
  (lengths, signatures per pass, the MIDI export's events); events, NSF
  and MIDI notes the same as the notes in one signature; the pickup put
  in, resized (an upbeat note stays at the bar's end), as x/8, refused at
  a whole bar, removed; the checker's summary; the metronome in the
  sequencer (each click's tick and accent in 4/4, 3/4 and 6/8 bars, and a
  6/8 count-in); in the app the WAV render against the same notes in one
  signature, the bar menu's change as one undo step with its status line,
  the transport editing the change in force at the playhead, the pickup
  from the Song tab and its undo, the roll's drawn bars with and without
  an order, copy and Ctrl+D over a 6/8 bar, `song_info`.
- Screenshots (looked at): `examples/time-signatures.score` in the roll
  at 1280x800 (two zooms), the grid and the Song tab, and at `--scale 2
  --size 1056x660` the roll, the grid and the Song tab. The header keeps
  its four rows on the tablet (transport, tools, Sections, Order); the
  transport's `1/4◆ ▾` fits in the first row. The context menus (the bar
  header's time part, the Song tab's menus) cannot be opened from the
  command line and were not screenshotted; their actions are tested.

### Left out

- The Android README (the product round forbids the Android repo); the
  manual says long-press for the bar menu, as for the tempo.
- An MCP tool that sets a time change by itself (`song_replace` with the
  TIME line does it; the brief asks only for `song_info`).
- Unroll drops the comments of TIME lines (the played song lays its bar
  map out again).
- The count-in display (`count 3`) still counts quarter notes, not the
  signature's own beats.
- Moving everything for a pickup does not move `tempo_attrs` or tempo
  comments keyed by tick (insert bars never did either).
- In a narrow pickup bar the flag of the change at bar 2 covers the
  pickup's section label in the roll header (as a tempo flag would).

### What to try

Desktop:
1. Open `skills/retromusiclab-score/examples/time-signatures.score`: the
   roll shows a one-beat bar 1, teal flags `4/4` at bar 2, `2/4` at 6,
   `6/8` at 7 and `4/4` at 11; zoom in (Ctrl+wheel) on bar 7: beat lines
   at the dotted quarters.
2. Click (metronome) on, play from bar 6: one 2/4 bar (two clicks), then
   eighths in 6/8 with the fourth lighter, then quarters again at bar 11.
3. Right-click the number of bar 13: under the tempo part set 3/4 and
   *Time signature change here*: the bars after 13 move, the notes stay;
   the status line says so. Ctrl+Z undoes it in one step.
4. Song tab > Time signature: tap `bar 007` to go there, tap `6/8` and
   make it 9/8; ✕ on bar 11 removes that change (the chorus goes on in
   9/8). Ctrl+Z each.
5. Song tab > Pickup… : 2 beats, Resize the pickup: the upbeat notes stay
   just before bar 2. No pickup: bar 1 and its two notes go.
6. With the playhead in the bridge, the transport shows `6/8◆`; pick 3/4
   there: the change at bar 7 becomes 3/4 (status line).
7. Assist > drums "rock" over bars 2-11: the 2/4 bar gets the 4/4 pattern
   cut and the status line says so; the 6/8 bars get a 6/8 groove.
8. Record (Ctrl+R) with the playhead in bar 8: the count-in is one 6/8
   bar.
9. File > Export > MIDI file, open it in another program (or back here):
   the time signature changes are there, bars line up.
10. Open any of your old songs: nothing changes (same check, same sound).

Tablet: long-press a bar number for the same menu (the denominator
buttons are finger-sized); the Song tab's Time signature list and
Pickup… open as menus on a tap; the transport's signature sits in the
first row.
