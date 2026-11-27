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
