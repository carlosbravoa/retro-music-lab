# Wave T: three new tutorials, guide notes, and a Learn list in levels

Written 2026-11-27. Read `docs/plans/product-round.md` first; its ground
rules (and those of `docs/plans/overnight-roadmap.md` it points to) apply
here unchanged: silent runs with a scratch `XDG_CONFIG_HOME`, no snap, no
adb, no APK, no push, `git add` by file name, commit trailers, the report
format. `docs/format-report-fugue.md` and `skills/gm-composer/` stay
untracked.

## What Carlos asked for

> a tutorial to be able to create your own jam session, like start manually
> creating a pattern (suggested) for percussion, then bass, and then leave
> it running for the live leads

He approved this plan: three new tutorials (Build a jam loop, Mix and
space, Song form), the suggested patterns shown as **ghost notes** in the
editors, and the tutorial list **organised by level or by type**, since
eight tutorials in a flat list is too many.

Today there are five tutorials in `app/src/tutorial.rs` (first-beat,
melody, accompany, sound, arrange). A `Step` is a title, a text, a
`prepare` and a `done` check on the live app; `touch_text` gives the
tablet wording. They are listed on the start page under LEARN and in
Help > Tutorials (`tutorial_list`), and `--tutorial <id>` starts one.

## Items

### 1. Guide notes

A tutorial step can carry a set of suggested notes for one track: "put
these here". Call them **guide notes** in code and in the text; "ghost
notes" is already taken by View > Ghost notes (other tracks drawn faintly,
`show_ghosts`), and the two must look different.

- A step names the track by role (drums, bass, lead, or the selected
  track) and gives a list of (bar, position in the bar, pitch or drum,
  length). Positions are resolved through the bar map, so they are right
  in any time signature, though the tutorials below set up 4/4.
- The piano roll and the grid draw each guide note that is not yet
  matched as a dashed outline in the accent colour with no fill, clearly
  apart from real notes and from the faint other-track ghosts. A matched
  one (a real note on that track with the same pitch whose start is
  within half a grid step) shows a small tick or simply disappears; pick
  whichever reads better in a screenshot and say which.
- Clicking or tapping inside an outline adds exactly that note (pitch,
  start, length), as one undo step, through the same path as a normal
  add. A click that is merely near still adds a normal note where the
  user clicked; nothing forces them onto the guide.
- The roll scrolls so the guide notes are in view when the step starts
  (pitch range and first bar), and the step selects the track when its
  `prepare` says so.
- A step's `done` can ask "at least N of the guide notes are matched";
  the tutorial window shows the count ("5 of 8"). Never demand all of
  them when the user is playing live: for a recorded step half is enough.
- Guide notes are view state only. They are never in the song, the save,
  the undo history, an export, the MCP song text or the audio. Closing
  the tutorial or leaving the step removes them.
- A "Fill it in for me" button in the tutorial window on any step with
  guide notes adds the missing ones in one undo step, so nobody is stuck
  (it stands in for "skip" on those steps; skip stays too).

### 2. Tutorial "Build a jam loop" (`jam`, about 10 minutes)

The by-hand version of Start jamming. The steps, to be adjusted where the
app's real behaviour disagrees (say so in the report):

1. **Set the stage.** A song with Lead, Bass and Drums; four bars; Loop
   and Click on. If there is no song, the step's text tells them to pick a
   chip on the start page; if the song is longer or in another key the
   tutorial works with what is there (the guide notes are written from
   the song's key and its first four bars, not hard-coded to A minor).
2. **Kick and snare by hand.** Guide notes on the drum track: kick on
   beats 1 and 3, snare on 2 and 4, bar 1 only. They click them in while
   the loop runs.
3. **Copy the bar.** Select bar 1 and duplicate it across the loop (the
   real shortcut and the touch way; check which actions exist).
4. **Hats live.** Record with Loop on and tap closed hats on eighths;
   guide notes show the eighths; done when recording has stopped and
   about half are there.
5. **Fix a pass.** Undo takes back a pass; Quantize tightens what stays.
   Done on a quantize (or strict) action in the undo history.
6. **Bass.** Select Bass. Guide notes: the root of i, i, VI, VII in the
   song's key (A, A, F, G in A minor; choose the equivalent for a major
   key, e.g. I, I, IV, V), one long note at the start of each bar, in a
   register the track's sound plays well. Entered with step entry or by
   clicking; then the text invites them to add notes of their own.
7. **Chords (optional step).** Chord mode on the pads or keys, one chord
   per bar on a third melodic track if the song has one; if the chip has
   no spare voice, skip this step rather than fight the chip. Decide by
   looking at what New song gives each chip, and say what you chose.
8. **Jam.** Select Lead, Snap key on, play over the loop without
   recording. Done when the transport ran and keys or pads were played.
9. **Keep a take.** Record a lead pass; Ctrl+Z if it was bad; done when
   the lead track gained notes and recording has stopped.
10. **Where next.** Save; points at "Arrange and export" and "Mix and
    space".

Tablet wording for every step that mentions a key or a shortcut.

### 3. Tutorial "Mix and space" (`mix`, about 6 minutes)

Needs SoundFont tracks for the sends to mean anything: the first step
opens the GM demo if the song has no GM track (ask before replacing a
dirty song, as the demo buttons already do), or uses the open song when
it has one.

Steps, roughly: open the mixer (View > Mixer); balance two tracks with
their faders while it plays; pan two tracks apart; raise the reverb send
on one track and hear it; pick a reverb type or time; set the master (and
what Normalise does); export audio (File > Export > Audio, FLAC or MP3 on
the desktop, FLAC or WAV on the tablet). Each `done` reads the song or an
existing flag (`tut.exported`); add small flags like the existing ones
where needed. The text says in one line that chip tracks have volume and
pan but no reverb send, if that is how the mixer behaves (check).

### 4. Tutorial "Song form" (`form`, about 8 minutes)

Works on the open song when it has at least 8 bars, otherwise offers a
demo. Steps, roughly: mark bars 1 to 4 as section A (Verse) and the next
four as B (Chorus); open the Order row and build A B A B; make the last
chorus play twice; transpose that last chorus up 2; give the chorus its
own key from the section menu and see the shading change; play from the
start and watch the transport show the pass; Unroll (explain what it does
and that it is optional, do not require it). Check each against the real
controls of wave R before writing the text.

### 5. The Learn list in levels

Eight tutorials need structure. Give each `Tutorial` a level and show
them grouped, in this order:

- **Start here:** Your first beat, Record a melody, Build a jam loop
- **Write and arrange:** Bass and chords with Assist, Arrange and export,
  Song form
- **Sound and mix:** Shape a sound, Mix and space

This grouping is a proposal: change it if the content ends up arguing
for another, and say why. Rules:

- The start page LEARN block and Help > Tutorials show the groups with
  their headings; a finished tutorial keeps its tick; each group shows
  how many are done ("2 of 3").
- One tutorial is marked as the suggested next one (the first unfinished
  in order), so a new user has one obvious thing to press.
- The start page must still fit at 1056x660 (the tablet) without the
  RECENT list being pushed off the screen: look at the screenshot. A
  compact form is expected there (for example the groups side by side as
  three columns, or one line per tutorial with the blurb only on hover or
  on the suggested one). Design for the tablet first.
- Finishing a tutorial offers the next one in its group (a button in the
  closing step or the status line), not only "Help > Tutorials has the
  others".
- `--tutorial` accepts the three new ids; its error text and `--help`
  list all eight.

### 6. Old tutorials

Do not rewrite the five existing ones. Two small things only:

- Where an existing step would clearly gain from guide notes (first-beat
  "Add a hit by hand": the open hat on the last eighth of bar 4), add
  them.
- Fix any step whose text or check went stale during waves O to S (the
  export step of "Arrange and export" now has an Export menu with Audio…;
  the key controls changed in wave R). Report what you changed.

### 7. Docs

Manual: the Learn paragraph (eight tutorials, levels, guide notes, "Fill
it in for me"), the `--tutorial` line. README if it lists the tutorials.
F1 list entry. One new screenshot in `docs/img/` showing guide notes in
the roll with the tutorial window (1280x800).

## Tests

- Every tutorial: ids unique, every step has text, every touch text
  refers to an existing step, every `manual` anchor exists in
  `docs/manual.md` (if such a test exists, extend it; else add it).
- For each new tutorial, a headless walk: build the starting state,
  perform each step's action through the app's own functions (not by
  setting the checked fields directly), and assert `done` flips from
  false to true at every step. This is the proof the tutorials can be
  finished.
- Guide notes: matching tolerance, click-inside adds the exact note as
  one undo step, "Fill it in for me" adds only the missing ones, guide
  notes are absent from the saved text and from a render (render with a
  tutorial step active equals render without).
- Tests that save settings set a scratch `XDG_CONFIG_HOME` first (wave Q
  overwrote the real settings file once; it must not happen again).

## Proof to put in the report

- `cargo test --workspace`, clippy `-D warnings`, release build, the
  Android lib check, `scripts/ci.sh`.
- The five demos render sample-identical to the baselines in
  `/tmp/claude-1000/-home-carlos-extended-devel-retro-music-maker/7b7311ff-4b81-49a5-b61f-258c69a676b6/scratchpad/base/`
  (this wave should not touch the engine at all).
- Screenshots you looked at, at 1280x800 and at `--scale 2 --size
  1056x660`: the start page with the grouped list; the jam tutorial on a
  guide-note step in the roll and in the grid (`--grid`); Help >
  Tutorials if it can be shown. `--tutorial <id>` opens at step 1; if a
  later step cannot be reached from the command line, add an
  `RML_TUTORIAL_STEP=<n>` environment variable for screenshots (jumping
  runs each earlier step's `prepare`), and document it next to the other
  `RML_` variables.
- Put scratch files in a new `wave-t` directory beside `base/`, and keep
  it small: `/tmp` has about 4 GB free. Delete
  `target/debug/incremental` if the disk drops under 6 GB free.

## Out of scope

More tutorials (Colours, Odd time, Chip tricks are for a later wave),
video or animated pointers, translating the tutorials, anything in the
Android repo, the engine, the file format.

End by appending `## Report` to this file (what was built, decisions and
where the brief was wrong, what was not verified on screen, a try-list
for desktop and tablet) and committing it.

## Report

Run 2026-11-27, unattended, on `main`.

### Commits

1. `f7e3098` app: guide notes, three new tutorials (jam, form, mix) and the Learn list in levels (items 1-6)
2. `f17355c` docs: eight tutorials in levels, guide notes and Fill it in for me, --tutorial ids, RML_TUTORIAL_STEP (item 7)
3. this report

The brief suggested separate commits for guide notes, the tutorials and
the Learn list. They share `tutorial.rs` and `ui.rs`: the roll's and the
grid's new `AddGuide` actions need match arms in `ui.rs` that call the
tutorial code, and the list lives in `tutorial.rs` next to the content,
so a commit with only one of them would not build. They went in one app
commit; the F1 entry went in with it.

### What was built

- **Guide notes** (`tutorial::Guide`, a step's `guide`): suggested notes
  on one track, positions from (bar, beats into the bar) through the bar
  map. The roll draws the open ones as dashed outlines in the accent
  colour with no fill (the Ghost notes of View > Ghost notes are filled
  and faint, snap marks solid); the grid shows the note's name in the
  accent colour inside a dashed cell outline in an empty cell where one
  starts. A click inside an outline adds exactly that note through the
  same path as a click on empty space (`App::add_note_on`, which
  `roll_add_note` now calls: one undo step, Snap key, auditioned); a
  click outside it adds a normal note. Matching: same pitch, start within
  half a grid step. The tutorial window shows "Guide notes: 5 of 8" and
  *Fill it in for me* (the missing ones, one undo step; skip stays). The
  roll and the grid scroll to them when the step starts (again after the
  roll's first frame, when its size is known), from the bar before the
  first one. They are view state: never in the song, the undo history,
  the save, an export, MCP or the audio; leaving the step or closing the
  tutorial drops them.
- **Build a jam loop** (`jam`, 10 steps), **Song form** (`form`, 8),
  **Mix and space** (`mix`, 8), with touch wording for every step that
  names a key or shortcut. A step can offer a button: *New NES song*
  (jam, without a song), *Open the NES demo* (form, without its section
  marks), *Open the General MIDI demo* (mix).
- **The Learn list in levels**: Start here (Your first beat, Record a
  melody, Build a jam loop), Write and arrange (Bass and chords with
  Assist, Arrange and export, Song form), Sound and mix (Shape a sound,
  Mix and space): the proposed grouping, kept. Start page: the three
  groups side by side, one line per tutorial (blurb on hover), "2 of 3"
  per group, the first unfinished one marked ▶ with its blurb on a line
  under the groups; RECENT moves beside LEARN when the window is wide
  enough, so both stay on a tablet's screen. Help > Tutorials shows the
  same groups with headings and counts. The last step of each tutorial
  has *Finish and start <next> ▸* (the next unfinished one in its group,
  else the first unfinished one), and the status line names it.
- `--tutorial` refuses an unknown id and lists all eight (it used to
  ignore it silently); `--help` lists them. `RML_TUTORIAL_STEP=<n>` opens
  a tutorial at step n, running each earlier step's `prepare`
  (documented in the manual's command line section with the
  undocumented `RML_ROLL_ZOOM`).
- **Old tutorials** (not rewritten): Your first beat's "Add a hit by
  hand" has the open-hat guide note on the last eighth of bar 4 (its
  text says to click inside the outline); Arrange and export says File >
  Export > MIDI file…; the melody touch text said "Turn on Scale" for
  what the transport calls Snap key; Bass and chords says Detect key
  keeps a key the song already has unless you click Use (wave R).

### Decisions where the brief was open

- **Matched guide notes disappear** rather than showing a tick: a tick
  on 10-point rows read as noise over the real note, and the window's
  count already says how many are done.
- **The tutorial window moves to the bottom right on a step with guide
  notes**: at the bottom left it covered bar 1, where most of them are.
- **Jam, step by step**: 1 done when the song has drums and a bass and
  Loop and Click are on (the step loops bars 1-4 itself); 2 kick and
  snare in bar 1 (all four); 3 the same in bars 2-4 (all twelve); 4 the
  closed hats on every eighth of bars 1-4, done when recording stopped
  and 16 of 32 match; 5 the top undo step is a quantize or strict made
  during the step; 6 the bass roots, one whole-bar note per bar, all four
  (not live); 7 Chord on and keys played; 8 the transport ran and keys
  were played; 9 the lead gained notes and recording stopped; 10 saved.
- **Bass roots**: i i VI VII for a key whose scale has a minor third
  (minors, dorian, phrygian...), else I I IV V, each root placed in
  E2..D#3 (MIDI 40-51): A2 A2 F2 G2 in A minor, C3 C3 F2 G2 in C major,
  the register the demos' bass uses on the NES triangle.
- **Chords step**: New song gives every chip Lead, Bass and Drums and no
  third melodic track, so the step plays chords live on the Lead with
  Chord mode, not recorded; a song with a third melodic track gets that
  track selected (and the text says ● would record them). Optional by
  its text; skip is there.
- **The bass step is by clicking** (the guide note has the whole bar's
  length); step entry is not taught there, because its notes take the
  Grid length and the bass keys' octave would need explaining. A
  stepped note still counts (matching ignores length).
- **Mix, step 1** is done with any song of two or more tracks; the GM
  demo button stays while the song has no General MIDI track. Balance
  wants two faders moved while it played; pan wants two tracks moved,
  one left and one right; the send wants one track's reverb raised; the
  room wants the reverb room or decay changed (Song tab, which the step
  opens); the master wants it moved; export waits for `tut.exported`.
- **Song form**: done checks are 8+ bars, 2+ sections, 4+ order
  entries, the last entry x2 or more, its transpose above 0, a section
  with a key; "play it through" needs the transport to run; Unroll is an
  always-done last step that explains it.

### What the brief got wrong

- "chip tracks have volume and pan but no reverb send, if that is how
  the mixer behaves (check)": they have sends. Wave P gave every track
  (chip, sample and SoundFont) the one reverb and chorus; the step says
  chip tracks take reverb too.
- "ask before replacing a dirty song, as the demo buttons already do":
  the demo buttons do not ask; `load_song` autosaves the old song first,
  so it comes back from File > Recent or the start page's Unsaved links.
  The tutorial's buttons do the same, and the mix step says so.
- "Select bar 1 and duplicate it across the loop": there is no Duplicate
  menu item. Desktop: right-click > Select all in this bar, then Ctrl+D
  three times (each press copies one bar later and selects the copy).
  Touch: long-press > Select all in this bar, long-press a note > Copy,
  long-press in bar 2 > Paste here, and the same for bars 3 and 4.
- "transpose that last chorus up 2": the Order entry's menu has −12 −1
  +1 +12 and a drag box, so the text says +1 twice.
- The NES demo, the obvious song for Song form, already has sections A
  and B; the offered demo drops them so they can be made by hand.
- `--scale 2 --size 1056x660` does not give the tablet's geometry here:
  the window is capped to this display's usable area, 1837x976 pixels,
  which is 918x488 points at scale 2 (the tablet has 1056x660 points).
  The start page was made to fit that smaller window too, and the
  tablet's real point size was checked with `--scale 1 --size 1056x660`.

### Checks

- `scripts/ci.sh` (scratch `XDG_CONFIG_HOME`): exit 0. Inside it `cargo
  test --workspace` 398 passed, 0 failed (the app's lib tests 149);
  `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo
  build --release` ok; `--check` OK on all 11 example scores; Android
  `cargo check` and `cargo clippy -D warnings` for
  `aarch64-linux-android` clean (also run on their own before the
  commit).
- The five demos render with the new binary to WAVs whose samples are
  identical to the baselines in `scratchpad/base/`; their `--check`
  output is identical too. No engine, format or MCP file changed.
- `~/.config/retromusiclab/settings` has the same md5 as before the
  wave (checked after every screenshot run and after the tests).
- New tests: the headless walk of all eight tutorials now covers jam,
  form and mix through the app's own functions (Ctrl shortcuts through
  `key_down`, `add_guide_note` and `fill_guide`, `select_all` and
  Ctrl+D, a live hat recording of 18 taps, `quantize_target`,
  `add_section_from_bars` (the "+ section" button's code, moved into a
  function for this), `play_again`, `edit_entry`, `apply_key_pick`,
  `mixer_set`, `master_set`, `take_offer`, an audio export when a
  SoundFont is found, else the MIDI export, which sets the same flag;
  I did not check which of the two ran here), and asserts every step of
  the new ones starts undone and ends done (except the always-done
  Unroll step). Also: ids unique, texts present, touch texts only for
  steps that exist and without Ctrl+, a touch text for every new step
  that names a shortcut, the list order, the suggested and next
  tutorial; the bass roots in four keys; guide matching (half a step
  either side, not more, not another pitch), a guide add is one undo
  step with the exact start, length and pitch, a near note does not
  match, Fill adds only the missing three in one step and nothing on a
  second press, the song text, `song_info` and a render are the same
  with a guide step on, guide notes go with the step and the tutorial;
  in the roll rig, a click inside an outline returns `AddGuide` with
  that note and a click a row away `AddNote`. The manual anchor test
  now also accepts `###` headings (Song form links to "The play order").

### Not verified on screen

- Help > Tutorials (a menu cannot be opened from the command line); the
  menu code is the list's, which the start page shows.
- A real click on an outline in the running window (the egui rig drives
  the roll with pointer events; the grid's click is not tested).
- A touch device: the touch texts and the tablet's finger-sized rows of
  the Learn list (`touch_first()` is false on the desktop).
- Steps after a jump show the state the earlier steps' `prepare` left,
  not what doing them would leave (e.g. hats with no kick and snare);
  the screenshots with a written bar 1 use a prepared file.

### Screenshots (scratchpad `wave-t/`, all looked at)

`start-desktop.png`, `start-tablet.png` (scale 2), `start-tablet-pts.png`
(1056x660 points), `jam2-roll.png`, `jam2-roll-tablet.png`,
`jam2-grid.png`, `jam2-grid-tablet.png`, `jam3-roll.png`,
`jam3-roll-tablet.png`, `jam4-hats.png`, `jam6-roll.png`,
`mix1-start.png`, `form1-tablet.png`. In `docs/img/`: `guide-notes.png`
(new) and `welcome.png` (redone: the old one showed the flat list).

### What to try

Desktop:
1. Start the app: the start page shows LEARN in three groups with RECENT
   beside it, Your first beat marked ▶.
2. Click Build a jam loop; click New NES song in the window; turn on Loop
   and Click; Next.
3. Click inside the four dashed outlines in bar 1 (and once outside one:
   a normal note); the count goes to 4 of 4. Next.
4. Right-click bar 1 > Select all in this bar, Ctrl+D three times.
5. Ctrl+R, tap G on the eighths for a pass or two, Ctrl+R; Assist >
   Quantize; then the bass outlines (or Fill it in for me), Chord, Jam,
   a take, Ctrl+S. The last step offers the next tutorial.
6. Help > Tutorials: the same groups with counts and ticks.
7. Mix and space from a chip song (Open the General MIDI demo), and Song
   form with the offered demo; at the end, Play from the start and watch
   the transport show Chorus 1/2 +2.
8. `retromusiclab --tutorial bogus` lists the eight ids.

Tablet (after the next APK): the same, with taps; check that the start
page shows RECENT without scrolling, the outlines are big enough to tap
at the roll's Fit zoom, and long-press > Copy / Paste here copies bar 1.

### Review fixes

- **Guide notes off screen at a small size.** The roll revealed them once,
  when the step began or one frame later, using the roll's size at that
  moment. That size was the default (800x500) or the first layout's, so at
  1056x660 the hats' row (HiHatC) was judged visible and stayed below the
  roll. `RollView::reveal_keep` now remembers the range and reveals it
  again whenever the note area changes size (first layout, a smaller
  window). It stops once the user scrolls or the step has no guide notes.
  Back and Next go through the same path; the grid still moves its
  cursor row and scrolls to it, and its columns are always laid out from
  the left. Checked at `--scale 1 --size 1056x660` and at 918x488 points
  (what this display caps `--scale 2` to): the hat outlines are on screen
  in both, and the kick/snare and bass outlines are on screen in the roll
  and the grid.
- **The window covering the guide notes.** The tutorial window now picks
  its side each frame: on a guide step, the side that covers less of the
  outlines on screen. In the roll that is their x range; in the grid it
  is the guide track's column. On a tie it goes right, because the first
  bars are on the left. In the 918x488 grid it now sits bottom left and
  the Drums column is clear. In the roll at that size the hats span the
  whole width, so the window still covers bars 2 to 4 there; bar 1 stays
  clear.
- **Steps that say to pick a track in the Tracks list** now count the
  track list as covered: the window goes right. At 1056x660 the
  bottom-left window covered the Bass and Drums rows (checked on screen).
  The one step where that hid the track the text asks for was Your first
  beat, step 2 "Select the Drums track". Record a melody step 1 and Shape
  a sound step 1 ask for Lead, which stayed visible; they move right too,
  by the same rule. The jam steps select their track themselves.
- **Tests.**
  - The roll rig, at 520x260 and then 420x200 points after a reveal made
    at the default size: the first guide outline must be inside the note
    area, and at least four of the sixteen. A user scroll afterwards must
    not be undone. The old code fails this test.
  - The pattern grid driven through egui pointer events: a click on the
    guide cell returns `AddGuide` with the guide's row, the drums column
    and exactly that note; the cell under it only moves the cursor. The
    app's handling is now `App::grid_add_guide`.
- **The mix walk's export** ran the audio export on this machine. Checked
  with strace on the test binary: it opened
  `/usr/share/sounds/sf2/default-GM.sf2` and wrote `mix.wav` in the
  test's temp directory. No MIDI file was written.
- **Checks**: `scripts/ci.sh` rerun after these fixes: exit 0, 400
  tests passed, 0 failed, clippy, the release build, the example scores
  and the Android check clean; the real settings file unchanged. New
  screenshots `fix-*.png` in the scratchpad's `wave-t/`, all looked at.
