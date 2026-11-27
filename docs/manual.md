# Retro Music Lab manual

Retro Music Lab is a retro music maker: you jam on the PC keyboard, a MIDI
controller or on-screen pads, the app keeps you in time and in key, and the
song plays on emulated sound chips (NES, Game Boy, C64 SID, Atari POKEY)
mixed with General MIDI SoundFont instruments. This manual follows the order
in which you meet things: the start page, playing, writing, recording,
sounds, arranging, finishing a song and getting it out of the app.

Contents: [Getting started](#getting-started) ·
[The main window](#the-main-window) · [Playing notes](#playing-notes) ·
[Writing drums and notes](#writing-drums-and-notes) · [Recording](#recording) ·
[Sounds](#sounds) · [Samples](#samples) · [Assist](#assist) ·
[Arranging](#arranging) · [Building a song](#building-a-song) ·
[Time signatures](#time-signatures) · [The mixer](#the-mixer) · [Saving and exporting](#saving-and-exporting) · [Sound output and MIDI out](#sound-output-and-midi-out) · [Setup tab](#the-setup-tab) ·
[Settings and display](#settings-and-display) ·
[Keyboard shortcuts](#keyboard-shortcuts) · [Android tablets](#android-tablets) ·
[Coding agents](#coding-agents) · [Command line](#command-line) ·
[For developers](#for-developers)

## Getting started

![The start page](img/welcome.png)

Retro Music Lab opens on the start page (also File > New):

- **Start a new song with** a chip: NES (2A03), Game Boy, C64 (SID), Atari
  (POKEY) or General MIDI. Every new song has three tracks, Lead, Bass and
  Drums, with sounds that suit the chip.
- **Start jamming** sets up a looping NES beat in A minor (when the song
  has no key) with the lead selected and the piano showing, so you can play
  over it at once. Every key sounds as itself; turn on Snap key if you want
  what you record moved into the key.
- **Hear a demo** loads and plays an 8-bar demo for a chip.
- **Open…** loads a `.score` (the app's own plain-text format) or a `.mid`.
- **Learn** lists eight interactive tutorials (also Help > Tutorials) in
  three groups, each with how many you have finished:
  - *Start here*: Your first beat, Record a melody, Build a jam loop
    (drums, then bass, by hand from suggested notes, then leads played
    over the loop);
  - *Write and arrange*: Bass and chords with Assist, Arrange and export,
    Song form (verse and chorus, a play order, a lifted last chorus, a key
    per section);
  - *Sound and mix*: Shape a sound, Mix and space (faders, pan, reverb,
    the master level, exporting the mix).

  The first one you have not finished is marked ▶ with its description
  under the groups, so there is always one obvious thing to press. Each
  step ticks itself off when you have done it; the last step links to the
  matching section of this manual and offers the next tutorial (the next
  one in its group, else the first one not yet done). A step that needs a
  song you do not have offers one (a new song, a demo).
  `retromusiclab --tutorial jam` starts one from the command line (ids:
  `first-beat`, `melody`, `jam`, `accompany`, `arrange`, `form`, `sound`,
  `mix`).
- **Guide notes.** Some steps suggest notes: dashed outlines in the accent
  colour, with no fill, in the piano roll and the pattern grid ("put these
  here"). Click or tap inside one to add exactly that note (pitch, start,
  length; one undo step, like any note you add); a click anywhere else
  adds a normal note where you clicked, so you are never forced onto them.
  An outline disappears once a real note of that pitch starts within half
  a grid step of it, and the tutorial window counts them ("5 of 8"). *Fill
  it in for me* adds the missing ones in one undo step. Guide notes are
  only drawn: they are not part of the song, its file, an export or what
  plays, and they go when the step or the tutorial ends. (View > Ghost
  notes is something else: the other tracks' notes drawn faintly and
  filled.)
- **Unsaved: …** links (when there are any) open work that was autosaved
  but never saved. If you closed the app with unsaved changes, it skips the
  start page and opens that song again (see Saving and exporting).

![A guide-note step of Build a jam loop: bar 1 written, the dashed outlines show bars 2 to 4](img/guide-notes.png)

F1 lists every shortcut. With View > Hints on, the status bar suggests what
to do next when nothing else is going on.

Installing: the snap bundles a SoundFont and fonts (`snapcraft`, then `sudo
snap install --dangerous retro-music-lab_*.snap`; `sudo snap connect
retro-music-lab:alsa` for hardware MIDI). From source: `cargo build --release`
with the SDL2 and OpenGL development libraries; the app looks for a GM
SoundFont in `$RML_SF2`, then `assets/*.sf2` (`scripts/get-soundfont.sh`
links a system one there), then `/usr/share/sounds/sf2/`. It loads after the
window opens: chip tracks play at once, General MIDI tracks are silent while
the status bar says *Loading SoundFont…*. File > Load SoundFont… loads
another one the same way, without a restart.

## The main window

![The main window with the NES demo](img/main.png)

- **Transport** (top): ◀◀ to the start (Home), play / stop (Space), record
  (Ctrl+R), undo ↶ and redo ↷, Loop (Ctrl+L), Click (the metronome, Ctrl+M),
  the position as bar:beat, tempo, the time signature at the playhead (see
  [Time signatures](#time-signatures)) and the key (see
  [Keys and scales](#keys-and-scales)), the Grid (note
  value for snapping and quantizing), Step (step entry), Snap time and Snap
  key (see [Snapping](#snapping)), Chord (chord mode), Roll / Grid (the two editors, Tab), Follow (scroll with
  the playhead; scrolling the time axis away pauses it and dims the button
  until the playhead is back in view, play starts, or you click Follow).
- **Sections** strip: the song's sections, a name box, + section and Vary
  (see [Arranging](#arranging)).
- **Tracks** (left): one row per track with mute (M), solo (S), volume and,
  under the name, the sound button (its kind and name, e.g. `NES lead`),
  which opens the [sound picker](#sounds). Click a track to select it: the
  selected track is what the keyboard plays and what recording writes into.
  Right-click (long-press) for rename, change sound, echo, reverb, chorus,
  move up and down, delete. + Add track adds one.
- **Piano roll** (centre): notes of the selected track, the other tracks as
  faint ghost notes, the bar header with sections and tempo flags, the
  velocity lane and, behind Vol, the volume lane.
- **Sound / Assist / Song / Setup** tabs (right): the selected track's
  sound and instrument editor; writing helpers; song settings (tempo
  changes, swing, master level, reverb room, Hardware accurate); app settings (sound output, MIDI
  input, SoundFont, see [The Setup tab](#the-setup-tab)).
- **Keyboard strip** (bottom): the on-screen piano with the PC key under
  each note; View > Big piano keys gives two octaves of finger-sized keys.
- **Status bar**: messages and hints, octave (oct − +) and velocity (vel),
  a MIDI activity dot, the oscilloscope, the checker's verdict (✓ check or
  N warnings), audio load and the chip units in use.

## Playing notes

- **PC keyboard**: `Z`–`/` plays from C3, `Q`–`]` from C4. PageUp / PageDown
  shift the octave, F2 / F3 the velocity (also oct and vel in the status
  bar). Esc stops every note.
- **What you hear is what you press.** A key, a pad, a finger on the piano
  or a MIDI note always sounds as itself. Snapping to the grid or the key
  happens when notes are written, not while you play (see
  [Snapping](#snapping)).
- **Chord mode** (Chord, Ctrl+H): one key plays a triad: the key you
  press, with the third and fifth of the song key's chord on it above (a
  note outside the key keeps its own pitch and takes the chord of the
  nearest key note).
- **MIDI input**: Setup tab > Input picks a port, `all inputs`, or none
  (`--midi-in name` or `--midi-in all` for one run); the choice is
  remembered. The desktop build also opens a virtual ALSA port, `Retro Music Lab
  in`, that any program can send to (`aconnect 'Arturia KeyStep' 'Retro Music Lab
  in'`, `aplaymidi -p 'Retro Music Lab in' song.mid`). Notes play the selected
  track at the controller's velocity, with chord mode. With
  *Channel 10 plays the drum track* on (the default), channel 10 goes to the
  drum track whatever is selected. The sustain pedal holds notes, CC 120/123
  stop everything, MIDI Start / Continue / Stop drive the transport.
  Pitch bend (range in Setup tab > Input, 1–12 semitones, default 2), the
  mod wheel and channel aftertouch (vibrato on chips, CC 1 on GM), CC 7
  volume and CC 11 expression play live on the track the notes go to; they
  are not saved, and Esc puts them back at rest. A program change on a
  General MIDI track sets its program as an undoable edit; chip and drum
  tracks ignore it. `RML_MIDI_LOG=1` prints every message to stderr.
- **Wheels** (View > Wheels; on by default on touch screens): a pitch bend
  ribbon that springs back when let go and a mod wheel left of the
  on-screen piano. Drag them with the mouse or a finger while another
  finger plays; a MIDI keyboard's wheels move them too.

![The Pads tab of the dock while the demo plays](img/pads.png)

- **Pads**: sixteen pads laid out like the numeric keypad (`7 8 9 -` /
  `4 5 6 +` / `1 2 3 Enter` / `0 . * /`) that play sounds rather than
  pitches. Banks: Drums (kick on `1`, snare on `2`, hats on `3` and `6`,
  toms, crash, ride), Scale (the key's degrees from the tonic above middle
  C), Chords (triads I to vii°) and Samples (the song's sample sounds, up to
  14). The bank follows the selected track until you pick one; NumLock
  cycles them. Hold keypad `+` for accented (127) or `-` for soft (55) hits,
  and Shift with a pad for note repeat on the grid. View > Pads (`--pads`)
  shows them on screen: several fingers play at once, Accent and Soft latch,
  ⟳ Repeat turns on note repeat, and right-click (or ✎ Edit, then tap) gives
  a pad another sound, a fixed note (Note…) or a sample. The pads have their
  own track (`plays:`): on Auto, drum pads play the drum track and scale or
  chord pads a melodic one, so you can play drums on the pads and the lead
  on the keyboard at once. The pads are a tab of the dock above the piano
  (see Settings and display): tap Pads again to collapse the dock, ✕ hides
  the tab; the dock's top edge drags to resize it.

## Writing drums and notes

In the **piano roll** (Roll, Tab switches):

- Click adds a note on the selected track (the Grid sets its length; with
  Snap time it starts on the grid line before the pointer, off exactly
  under it; with Snap key a note on a row outside the key lands on the
  nearest key row and the status bar says so, e.g. `C#4 → D4 (Snap key)`), drag
  moves notes (by whole grid steps with Snap time, freely without), drag a note's right edge to resize, Delete removes the
  selection. Drag on empty space draws a selection box (Shift adds, Ctrl
  toggles; on touch, turn on Select in the roll header first). Shift+click
  or Ctrl+click adds one note to the selection (again takes it out; Ctrl+click
  on empty space adds no note), Ctrl+A selects the whole track.
- Dragging any selected note moves the whole selection, dragging the right
  edge of one lengthens or shortens them all (the status bar says so while
  the pointer rests on a selected note). A drag on a note that is not
  selected selects just it, Ctrl+drag adds it to the selection first. The
  drag is decided where the button went down: the right 6 points of a note
  are its edge (half of a very short note), so a 16th can still be moved.
- Copy, cut and paste: Ctrl+C / Ctrl+X / Ctrl+V (paste lands at the start
  of the playhead's bar; Ctrl+Shift+V after the track's last note).
  Right-click empty space for Paste here and Select all in this bar. The
  clipboard also holds the notes as `.score` lines, so you can paste them
  into a text editor or a chat with a coding agent.
- Ctrl+D duplicates the selection one phrase later; arrows nudge it.
- Right-click a note (long-press) for chip effects: arpeggio, slide, duty,
  vibrato, and Clear all effects. Notes with effects show a dot.
- The velocity lane under the roll: drag over notes to set their velocity.
- Navigation: the wheel scrolls pitch, Shift+wheel time, Ctrl+wheel zooms
  time about the pointer (a notch is 15 %; a trackpad pinch does the same),
  Ctrl+Shift+wheel or Alt+wheel makes the rows taller or shorter,
  Alt+drag or middle-drag pans. On touch: two fingers pinch and pan, and
  − + Fit in the roll header size the rows. Click the bar header to move
  the playhead. Home / End go to the start / the last bar with notes.
- Rows of the song key's scale are shaded (View > Shade scale rows); the
  tonic a little stronger, minor's raised sixth and seventh fainter. Inside a
  section with a key of its own its bars are shaded in that key.
- Undo / redo: Ctrl+Z / Ctrl+Y or ↶ ↷; the roll scrolls to the change and
  selects its track. Edit > History jumps several steps at once.

![The pattern grid](img/grid.png)

The **pattern grid** (Grid) is a tracker view: one column per track, one row
per grid step. Arrows move the cursor, piano keys write a note there and
advance, Delete clears a cell, Ctrl+C / Ctrl+V copy the cell and paste at
the cursor. Right-click a bar row's position for the tempo menu.

**Step entry** (Step, Ctrl+E): with the transport stopped, every key you
press writes a note at the playhead and moves on by the grid (a chord in
chord mode; with Snap time off the note starts at the playhead exactly;
with Snap key a note outside the key is written on the nearest key note,
also in the pattern grid); Enter, or the Rest button beside Step, leaves a rest. Ctrl+Shift+L
loops the bars of the selection.

## Recording

Press record (Ctrl+R): a one-bar count-in clicks, then everything you play
on the selected track (keyboard, MIDI, pads) is written exactly as you
played it, so the roll shows your timing while you record. With Loop on,
every pass adds notes (each pass is committed when the loop wraps), so you
can build a drum part a hit at a time; without it recording runs on past
the end of the song. Pads and channel-10 notes record into the track they
play on. Inside a repeated section's second pass, notes land in the bars
the section repeats.

When you stop, the recording is snapped (see [Snapping](#snapping)):
everything recorded since you pressed record, every pass, in one go. The
status bar says what happened, e.g. `Recorded 14 notes into track 1 · 12
moved to 1/16, 3 into A minor (Ctrl+Z undoes the snap)`. The snap is its
own undo step after the recording, so one Ctrl+Z gives back exactly what
you played and a second one removes the take.

Assist > Timing tidies a take afterwards (see [Assist](#assist)).

## Snapping

Two toggles in the transport bar decide what happens to notes when they are
written. Neither ever changes what you hear while you play.

- **Snap time** (Ctrl+T, on by default): notes move to the Grid value.
  A recording is snapped when you stop it, start and length; notes played
  against a swung song have the swing taken out first, so a late off-beat
  lands on the straight grid and plays swung again. A note you click in
  the roll starts on the grid, a drag moves by whole grid steps, step entry
  writes on the grid. Off, notes stay exactly where you played, clicked or
  dragged them (the grid lines are still drawn; resizing still goes by the
  grid). A raw note keeps its played timing on a swung song too: only a
  note exactly on an off-beat grid line is swung.
- **Snap key** (Ctrl+K, off by default): notes outside the key move to
  its nearest note (half way between, they go up), a recording when you
  stop it, a note you click or step in at once. The key is the one where
  the note is: its section's key, else the song's. In a minor key the
  raised sixth and seventh stay (a played G# in A minor is kept); in E
  blues the blue note Bb stays and F moves to E. Drum tracks are left
  alone. With no key in the song it does nothing (the status bar hint says
  so); a chromatic key moves nothing.

Notes a snap moved are outlined in orange for about three seconds, with a
faint ghost where they were. Both toggles are remembered.

## Sounds

![The sound picker on the NES demo's lead](img/picker.png)

Every track's sound is chosen in the **sound picker**. Open it with the
sound button under the track's name, **Change sound…** at the top of the
Sound tab or in the track's right-click (long-press) menu, or Ctrl+I for the
selected track. The track it opens for becomes the selected one.

- The **search box** at the top looks through every list at once (try
  `bass`, `piano`, `kit`, `nes`); the categories on the left then show how
  many matches each has.
- **This song**: the song's sounds, with their kind and the tracks that use
  them. Picking one shares it with this track.
- **General MIDI**: the 128 SoundFont programs under their 16 families
  (Piano, Chromatic percussion, Organ, … Sound effects), with the Drum kit
  first on a drum track. On a plain GM track a program changes the track's
  program, no new sound. When the track has a SoundFont sound, that sound
  gets the new program if no other track uses it, else the track gets its
  own copy. A melodic program on a drum track moves it off channel 10.
- **Chips**: the templates of each chip (NES, Game Boy, C64 SID, Atari
  POKEY): leads, bass, pluck, organ, pad, noise, arpeggio chords and the
  drum kit. Each one adds a new sound to the song.
- **Samples**: a WAV file (the file dialog opens after Use), a kit of WAVs,
  an NES DMC sample or DMC kit (see [Samples](#samples)).
- **My presets**: your saved sounds; right-click (long-press) one to delete
  it.

A MIDI device is not a sound in the picker: it is the app's sound output
(Setup tab, see [Sound output and MIDI out](#sound-output-and-midi-out)),
and every track plays on it once chosen. A song that already has a
`midi=out` sound keeps it under This song.

The current sound is marked ● in orange. Click a sound to choose it, then
**▶ Audition** plays a short phrase on the track with that sound (kick, hat,
snare, hat for kits) and **Use** puts it on the track as one undo step
(`sound of Lead: Pluck`); a double-click uses it at once. On a touch
screen a tap chooses and plays it. Cancel, Esc, Back or a click outside the
picker leaves the track as it was. Audition plays over the song if it is
running, so you hear the sound in context.

The **Sound tab** shows the selected track's sound and edits it:

- **Change sound…** opens the picker; the small **+ New sound** menu still
  adds a template, kit, preset, SoundFont program or sampler sound straight
  into the editor.
- **Track effects**: Echo, Reverb and Chorus (see [Building a song](#building-a-song)).
- **Instrument editor**: name, Audition, Save preset (to your library, for
  every song), then the chip's controls: voice (pulse, triangle, noise,
  wave, DMC…), duty or waveform, drum kit, the envelope (attack, decay,
  sustain, release, with a graph and presets), and modulation (vibrato,
  arpeggio and duty macros). The SID adds its filter and ring / sync, the
  POKEY its distortions and clock, the Game Boy its wavetable. Last comes
  **On a MIDI device**: the General MIDI **Program** the sound plays when a
  MIDI device is the sound output (`gm=`; *auto* shows the one the app
  picks for the voice) and, for drums, the **Drum** every note plays on
  channel 10 (`gmkey=`; *auto* for a noise sound plays by pitch, see
  below). The chips ignore both.
- File > Save as template keeps a whole set of sounds and tracks for new
  songs.

**Hardware accurate** (Song tab, `strict: 1` in the file): by default a
song is not bound to the hardware. When a chip runs out of voices another
unit of it is added, any sound takes chords and drums ring together; a peak
limiter turns the mix down rather than clipping. Hardware accurate keeps one
real chip: one note per sound unless its `poly=` says otherwise, voices are
stolen, and drum hits cut each other on the shared channel, as on the
console. The NSF export always plays this way.

![The Channels tab while the demo plays](img/channels.png)

**Channels** (View > Channels, a tab of the dock above the piano) shows
every chip's hardware channels side by side (NES Pulse 1, Pulse 2,
Triangle, Noise, DPCM; Game Boy Wave; SID Voice 1-3; POKEY Ch 1-4), each
with the sound, track and note on it and a level bar. Without Hardware accurate, extra chips show as
`#2`, `#3`, so you see when a song needs more than the real chip.

## Samples

Any WAV (8/16/24/32-bit or float, mono or stereo, any rate) can be a sound:

- **File > Import sample…**, or drop a `.wav` on the window (desktop): a new
  sound named after the file on a new track, playing the file at its own
  speed on C4 and pitched from there.
- **The sound picker's Samples** (or Sound tab > + New sound > Sampler): a
  WAV for this track, a kit of WAVs (add drums in the editor and pick a file
  for each; each plays to its end), or the NES DMC.
- In the editor, **Sample…** replaces the file; Root sets the key that plays
  it unchanged, Loop holds it while the key is down, and the envelope shapes
  it (2 ms attack by default, so nothing clicks).
- **NES DMC**: Voice > DMC: DPCM samples encodes the WAV to the console's
  1-bit delta format at one of 16 rates (Rate; lower is grittier and leaves
  room to pitch up); DMC: 7-bit PCM plays it as games did through `$4011`.
  With Hardware accurate on it is the fifth NES channel, one sample at a
  time.

Until the song is saved the sound points at the original file; saving copies
it into `<song name>.samples/` beside the `.score`, so the folder can be
moved or shared whole. A missing file plays silence and shows as a warning
(red in the editor, and in Check song). The Samples pad bank plays the
song's sample sounds.

## Assist

The **Assist tab** writes and tidies parts for the bar range at its top
(Bars … to …; `song` sets the whole song):

- **Drums**: pick a style and Write pattern (kick, snare and hats on the drum
  track, created if missing); Fill in writes a one-bar fill before the next
  section, cycling three variants.
- **Accompaniment**: type a progression (`Am F C G`, bars separated by `|`),
  pick bass and comp styles and Generate bass + comp: Bass and Comp tracks
  for the range.
- **Timing**: Quantize (strength and swing) the selected notes or the whole
  track to the Grid, Humanize, or Strict (full quantize, four velocity
  levels, no doubled notes).
- **Harmony**: Detect key (major or minor; a song without a key gets it,
  a song that has one keeps it and Detect offers its answer with Use and
  Keep, so a mode you chose is never overwritten), show chords (the chord
  of each bar in the roll header, in its section's key), out-of-key notes
  outlined in red, and Snap strong beats (notes on beats 1 and 3 move to
  the nearest chord tone).

## Keys and scales

The transport's key button shows the key at the playhead, with ◆ when it
is a section's own. Tap it for the picker: a tonic menu and a scale menu
(Common: major, minor, harmonic minor, melodic minor; Modes: dorian,
phrygian, lydian, mixolydian, locrian; Pentatonic and blues: major
pentatonic, minor pentatonic, blues; None: chromatic), the scale's notes
written out under them, a field to type a key (`E blues`, `F# maj`, `Dm`)
and No key. When the playhead is in a section, the section's key is under
the song's, with Same as the song.

Everything that uses the key uses the scale: Snap key, the shading, the
Scale pads (five pads to the octave for a pentatonic, six for the blues,
then octaves), chord mode and the Chords pads (triads of scale tones; the
pentatonic scales, the blues and chromatic use their parent major or
minor), Vary's diatonic steps, Modulate and the counter-line. `minor`
accepts the raised sixth and seventh of the harmonic and melodic minor for
the checker, Snap key and the out-of-key outline; chords keep the natural
minor's. Chromatic is no key constraint at all, but its tonic still names
the notes. Check song groups out-of-key notes per track and section, each
judged in the key it is in; `--check --all` on the command line lists
every one.

## Arranging

![A repeated section: the later passes are ghosted copies](img/repeats.png)

Sections are named bar ranges. Select one in the strip to loop it; then:

- **+ section** marks the Assist tab's bar range, the name box renames,
  `bars < >` moves the section's written bars (the notes move), Dup copies
  it right after itself, Delete bars removes it and its bars, `x` forgets
  the marker and keeps the music.
- **Repeat** (`x2` … `x8`): the section plays that many times in a row and
  everything after it plays later. The roll draws the later passes as
  ghosted copies after the section, with an `x2` badge on the section and
  "A 2/3" over each pass; a ghosted note is the written one, so editing it
  (in any pass) edits them all. The transport shows the written bar and
  which pass is playing (`2/2`). Loops, seeks and the MIDI, WAV and NSF
  exports all play the repeats. **Unroll** writes the repeats (and the
  play order, below) out as real bars.
- **Vary** makes variations of the selected track or section: transpose,
  diatonic steps, octave, invert, thin, retrograde, accents; Counter-line
  writes a second melody that answers the first on a new track.
- **Key…**: *Key of this section* gives the section a key of its own (the
  same tonic and scale menus as the transport; *Same as the song* removes
  it); its chip in the strip then shows it (`Middle [11-12] · Bb major`).
  Play transposed plays the section transposed (a `+2` badge in the roll
  header) without touching the notes; the section key is the key the notes
  are written in, so a transposed last chorus needs none. Modulate to…
  rewrites its melodic notes degree for degree from the section's key into
  another and sets the section's key to it (none when that is the song
  key); ±1 / ±12 move them. Drum tracks are never transposed.
- **Sounds…** gives tracks another sound inside the section.

### The play order

![A play order: the later passes ghosted with their badges, a section left out after the end](img/order.png)

A chorus that comes back later does not have to be written twice. Select
the section and press **Play again**: the **Order** row under the sections
now lists what plays, in order, one chip per entry (`Intro Verse Chorus
Verse Chorus Break Chorus+2`). The first Play again starts the order from
the sections as they stand (bars with notes outside every section get a
section of their own), so what plays changes only by the new entry; the
new one goes after the entry you last picked, else at the end.

- Tap an entry for its menu: **Transpose** (−12, −1, +1, +12 or a number;
  the pass plays that much higher on top of the section's own transpose,
  drums never move), **Times** (`Chorus x2` plays it twice there), **Move
  left / right**, **Play from here**, **Remove**. On the desktop, drag an
  entry onto another to move it. An entry whose name matches no section
  shows `?` and is skipped (the checker calls it an error).
- With an order the song is exactly that sequence: sections not named, and
  bars outside every section, do not play (Check song lists them as info).
  **Use the written order** removes the order; the song plays bar 1 to the
  end again. **Unroll** writes the played song out as real bars (later
  passes named `Chorus 2`, `Chorus 3`) and drops the order.
- The roll shows the song as it plays: the first time a section plays its
  notes are the written ones; every later time is ghosted with a badge
  (`Chorus 3/3 +2`) and drawn at that pass's transpose. Editing a ghosted
  note (or clicking a new one into a ghosted pass) edits the written notes,
  with the pass's transpose taken out. Sections the order leaves out are
  drawn after the end line, veiled and marked *not played*; they stay
  editable there and in the pattern grid, which always shows the written
  bars.
- The transport shows the written bar and, with an order, the section and
  which time it plays (`Chorus 3/3 +2`). A loop over a section (select it)
  loops the pass the playhead is in; seeking to a written bar goes to that
  bar in the pass you are in, else the next one that plays it. Recording
  during a later pass writes into the section's written bars. Without a
  custom loop, Loop repeats the whole played song.
- Everything that plays follows the order: the speakers and a MIDI device,
  the WAV and audio exports and stems, the MIDI export (a section key's
  signature at each of its passes) and the NSF. Tempo changes and the
  volume and pan lanes are those of the written bars each pass plays, set
  again where the order jumps.
- In the file it is a `## PLAY` line after the SECTION lines; see the
  format's "Play order". Assist and Vary still work on written bars.

## Building a song

![The volume lane and Check song](img/building.png)

The tricks every chiptune uses to stretch a four-bar idea, as settings that
leave the written notes alone (they are kept in the `.score` file, the
exports write what they sound like, and the checker counts them):

- **Tempo changes**: right-click a bar number in the roll (or a bar row in
  the grid; long-press on touch) for Tempo change here; it shows as an
  orange flag with its bpm. The Song tab lists them (tap a position to go
  there, drag the bpm, ✕ removes) and adds one at the playhead's bar.
  Time signature changes are made the same way; see
  [Time signatures](#time-signatures).
- **Echo**: Sound tab > Track effects > Echo (or the track's right-click
  menu): delay in beats with 1/8, dotted 1/8, 1/4 and 1/4T shortcuts, each
  repeat's volume and the number of repeats. The roll outlines the echoes
  faintly. Freeze echo to notes writes them as real notes.
- **Reverb and chorus**: Sound tab > Track effects > Reverb and Chorus (or
  the track's right-click menu, or the [Mixer](#the-mixer)): how much of
  the track goes to the song's one reverb and one chorus, 0 to 100. Every
  kind of sound shares them, so a chip lead and a SoundFont pad sit in the
  same room. Song tab > Reverb room picks the room (room, hall, plate) and
  decay sets how long it rings, in seconds. 20 is a little room, 40 a clear
  space, 70 and up a wash; drums usually want less than the rest. A new
  General MIDI song starts with 20 on its tracks (10 on the drums), and so
  do the tracks Assist adds to it; chip songs start dry. A track at 0 sends
  nothing, so songs from before sound as they did. The tail rings on after
  Stop. With Hardware accurate (one real chip, one mono mix) the chips go
  to the reverb together, at the largest chip track's send; a MIDI device
  gets the sends as CC 91 and CC 93; an NSF cannot carry them.
- **Volume lane**: Vol, left of the velocity lane (or View > Volume lane):
  click adds a point, drag moves it, right-click removes it, double-click
  clears the lane (touch: tap, drag, long-press, double-tap). Chips read the
  level at each note's start.
- **Pan lane**: Pan, under Vol (or View > Pan lane), edited the same way:
  up is right, down is left, the middle line is the centre. While a track
  has points they are its pan; without, the faint line shows the track's
  own pan. Every track follows it while it plays (also in the WAV export)
  and on a MIDI device. A chip track that is not centred (its `pan=` or
  its lane) plays on chip units of its own, panned on the speakers; the
  Game Boy's per-voice `pan=l|r|c` still applies inside. With `strict: 1`
  (one real chip, mono) chip tracks stay centred on the speakers. Each
  point is one undo step, as on the volume lane.
- **Swing**: the Song tab's slider (0-60 %) plays every second grid note
  late.
- **Ghost notes**: View > Ghost notes draws the other tracks faintly behind
  the selected one; drums only behind drums.
- **Check song**: the status bar shows `✓ check` or `N warnings`; click it
  (or View > Check song) for the list in the dock's Check song tab, with Go
  to each finding's track and notes; click the verdict again to collapse
  the dock. The dock's tab row shows the verdict too, whichever tab is open.

`skills/retromusiclab-score/examples/song-building.score` uses all of them;
`examples/mixer.score` is mixed with reverb, chorus, pan and a master level.

## Time signatures

![A pickup, 4/4, a 2/4 bar and a 6/8 bridge, with the Song tab's list](img/time-signatures.png)

A song can change its time signature at any bar line, and start on an
upbeat.

- **A change**: right-click a bar number in the roll (or a bar row in the
  grid; long-press on touch). Under the tempo part of the menu: the
  numerator (1 to 16), the denominator (2, 4, 8 or 16) and *Time
  signature change here*. From that bar on, bars have the new signature
  until the next change. The roll marks a change with a teal flag and the
  signature, left of its bar line; the grid's bar row shows it. The same
  menu on a bar with a change changes it or removes it.
- **What moves**: the notes keep their place in time and the bar lines
  after the change move. A later change, and a section that starts or ends
  later, keep their place when it is still on a bar line; otherwise they
  move to the nearest bar line and the status line says which. Each change
  is one undo step.
- **The transport** shows the signature at the playhead (◆ when the song
  has changes). Picking one there changes the signature in force at the
  playhead: the song's (bar 1's) or the last change before it, and the
  status line says which.
- **Song tab > Time signature** lists bar 1's signature and every change:
  tap the bar to go there, the signature to change it, ✕ to remove it;
  *+ Time change at bar N* adds one at the playhead's bar.
- **Pickup…** (Song tab): an upbeat. Give it a length in beats (quarter
  notes, in quarters of a beat) and bar 1 becomes a short bar of that
  length: the music moves one bar on and the first full bar is bar 2
  (there is no bar 0). With a pickup there, Pickup… resizes it (the music
  after it moves with its end, so the upbeat stays an upbeat) or takes it
  out (deleting bar 1 and its notes).
- **Bars stay bars**: insert, delete and duplicate bars keep each bar's
  signature (inserted bars continue the bar before them); sections, the
  play order and repeats play their bars in their own signatures; Ctrl+D
  copies whole bars of their own length; Loop selection, paste at the
  playhead's bar and End use the bars as they are.
- **The click** follows the bar it is in: quarters in x/4 (5/4 as 3+2,
  7/4 as 4+3), eighths in x/8 with the first of each group lighter than the
  bar's first beat (6/8, 9/8 and 12/8 in threes, 7/8 as 2+2+3, 5/8 as
  3+2), halves in x/2. The count-in before recording is one bar of the
  signature at the playhead.
- **Assist** writes each drum style's own pattern in 3/4 and 6/8 bars; in
  other signatures it cuts the 4/4 pattern to the bar or runs it on, and
  the status line says so. Fills put the fill in the second half of any
  bar; chords, bass and comp fill each bar's own length.
- **Exports** play time, not bars: the WAV, audio, stems and NSF sound the
  same as the notes written in one signature. The MIDI export writes a
  time signature at every change (each pass of a repeat or a play order),
  and opening a MIDI file turns its time signature events into changes.
- In the file: `time_signature:` is bar 1's, and `## TIME 9 6/8` changes it
  from bar 9; beats in positions stay quarter notes (a 6/8 bar runs from
  `01.00` to `03.50`). See the format's "Time signatures".

## The mixer

![The mixer under a five-track song](img/mixer.png)

View > Mixer adds a Mixer tab to the dock above the piano: every track's
level and controls side by side, and the song's master level.

- **A strip per track**, in track order (scroll sideways when they do not
  fit): the track's name (tap it to select the track), its sound (tap to
  change it), a level meter with a peak-hold line beside the volume fader,
  pan, the reverb (rev) and chorus (cho) sends, mute (M) and solo (S). The
  controls write the same `vol=`, `pan=`, `reverb=` and `chorus=` the track
  list and the Sound tab write, and mute and solo are the track list's.
- **Heard while it moves.** Dragging a fader changes the sound at once
  without stopping what plays: pan, the sends and the master level move
  sounding notes; a new volume is heard from the next note (a held note
  keeps its level, as with a volume lane). A drag, from press to release,
  is one undo step. Double-click (double-tap) a fader, pan or send to put
  it back (volume 100, centre, 0).
- **Automated.** A track with a volume or pan lane shows the lane's value
  at the playhead as a moving mark on its fader (blue) or pan (orange) and
  `auto`. Dragging still sets the track's own value (the lane scales the
  volume; the pan lane decides the pan while it exists), and the status bar
  says so.
- **Meters** read the track's level in the output, after its volume and
  the master level, in dB (the red line is full scale). SoundFont tracks
  are measured from the synth's own voices (the sum of a chord's voices'
  peaks, so a chord reads a little high); chip and sample tracks are an
  estimate from their channels' levels (the Channels tab's figures).
- **The master strip** (always at the right): the master fader (the
  header's `master:`, 0 to 200 %, applied before the limiter), a stereo
  meter of the output with its peak in dB, what the limiters take off
  (`limit`: the master limiter on the whole mix; `chips`: the chip mix's
  own), and a clip light. The master limiter leaves anything under full
  scale untouched and holds peaks under it; the clip light comes on when
  it had to, and stays lit until you tap it. The room's name and decay
  are shown above (change them in the Song tab).

When the dock is too short for whole strips (a small window, a tablet),
the mixer turns compact: the master is a row at the top (its slider,
stereo meter, peak, limiter reduction and clip light) and each track is one
row under it with its name, a meter, a volume slider, pan, reverb, chorus,
M and S, scrolling up and down; the gestures are the same. Drag the dock's
top edge up to get the strips back. On a tablet every control is
finger-sized.

## Saving and exporting

- **Save** (Ctrl+S) writes a `.score`: plain text you can read, diff, edit by
  hand or hand to a coding agent (format: `docs/score-format-v2.md`). A
  save keeps what you wrote: note names keep their spelling (`Bb4` in G
  minor stays `Bb4`, an `E#4` stays `E#4`; notes you enter are spelled for
  the song's key: its own notes with its letters, raised degrees as sharps
  or naturals, lowered ones as flats, sharps when the song has no key),
  `#` comment lines stay in the header and with the note, track, section or
  lane they precede (a comment at the end of a note line stays on it), and
  positions keep every decimal they need (a 64th is `02.0625`). Deleting a
  note deletes its comments. **Save as** with a `.mid` name writes a MIDI
  file instead, like Export > MIDI file; the song keeps its own file.
- **Autosave.** You never lose work by closing the app, and it never asks
  whether to save. While a song has unsaved changes the app keeps a copy
  in a side file, never over the song's own file: about three seconds after
  your last edit (at least every two minutes while you keep editing),
  before New, Open, a demo or Start jamming replace the song, when you
  quit, when Android sends the app to the background, and if it ever
  crashes. The title's `•` tells the song has unsaved changes.
- **Restore.** The next start opens the newest unsaved work by itself (when
  no song is named on the command line), and the status bar says
  `Restored unsaved tune.score from 14:32`. Opening a song that has unsaved work
  waiting does the same: you get your changes, the file on disk is still
  the last saved one. **Save** keeps the changes and removes the side file.
- **File > Revert to saved** drops the unsaved changes and reloads the file
  (enabled while a song with a file has unsaved changes).
- **Other unsaved work** (another song you edited, or an untitled one) is
  listed on the start page and at the bottom of **File > Open recent**:
  `Unsaved: tune.score, yesterday 14:32`. Up to five untitled songs are
  kept. The side files live in `~/.config/retromusiclab/autosave/` (the
  app's private storage on Android): one `.score` per song, named after the
  song with a short code, and a `.origin` file next to it naming the song's
  file. A side file that matches its song exactly is deleted when the app
  looks at it.
- **File > Export > MIDI file** writes a standard MIDI file as the song
  plays on a MIDI device (repeats, echoes, transposed sections, `cut=` and
  swing included): each track on the channel, program and bank the device
  gets, its `vol=` and `pan=` as CC 7 and CC 10 at the start (`vol=100` is
  CC 7 = 100), its `reverb=` and `chorus=` as CC 91 and CC 93 (when any
  track sends: 0 on tracks without), and its volume and pan lanes as CC 7
  / CC 10 along the song.
  Tracks sharing a channel (two drum tracks on channel 10) leave the
  channel's volume and pan to the first and put their own volume in the
  velocities. A section's sound swap is a program change at the section's
  start and the track's own program at its end (a percussion sound plays
  its notes on channel 10 for those bars); `key:` becomes a key signature
  (major and minor keys); `slide=` is pitch bend (bend range first, back to
  the centre after the note), `vib=` CC 1 and `duty=` CC 70. Opening a MIDI
  file reads its key signature into `key:` and each track's starting CC 7,
  CC 10, CC 91 and CC 93 into `vol=`, `pan=`, `reverb=` and `chorus=`.
  `retromusiclab song.score --export-midi out.mid` does the same headless.
- **File > Export > Audio…** renders the song to an audio file in the
  background; the status bar counts the percent, then shows the length,
  the peak, the normalise gain and the file size (`Exported song.flac
  (127.0 s, peak 0.89, normalised +4.5 dB, 14.2 MB)`). The file name's
  extension picks the format, and the save dialog lists the four (on the
  tablet the browser has a button per format instead):
  - **FLAC** (`.flac`): lossless, about half the size of a WAV; for an
    archive or another program.
  - **MP3** (`.mp3`): about 190 kbit/s (LAME V2), for a phone, a chat or a
    video; the file carries LAME's Info frame, so players start on the
    first sample and show the right length.
  - **OGG Vorbis** (`.ogg`): about 160 kbit/s (q5), smaller than an MP3 at
    the same quality.
  - **WAV** (`.wav`): uncompressed, as before.

  The last format used is remembered and is the next export's default
  extension. **WAV bit depth** (16 or 24, remembered) sets WAV and FLAC:
  24-bit keeps quiet fades finer. **Quality** (Smaller, Standard, Best,
  remembered) sets MP3 (LAME V5 / V2 / V0, about 130 / 190 / 245 kbit/s)
  and OGG (q3 / q5 / q8, about 112 / 160 / 256 kbit/s). The tablet build
  writes FLAC and WAV only: the MP3 and Vorbis encoders are C libraries
  the Android build leaves out.

  Every file carries the song's tags: the title, the Song tab's **Artist**
  and **Album** (`artist:` and `album:` in the file), the year and `Retro
  Music Lab` as the encoder, as comments in FLAC and OGG, ID3v2 in MP3 and
  a LIST/INFO chunk at the end of a WAV (only when the song has a title,
  artist or album). A song with reverb or chorus gets its tail: the export
  goes on after the last note until the tail falls under −80 dBFS (at most
  6 s more). **Normalise audio exports** (a check item in File > Export, on
  by default, remembered) scales the export so its loudest moment is at
  −1 dBFS and the status line says by how much (`normalised +9.4 dB`);
  silence is left alone. Off, the file is the mix as it plays (the
  `master:` level included). `retromusiclab song.score --render out.flac`
  does the same headless (the extension picks the format; `--bits 24`,
  `--quality best`), writing the raw mix unless you add `--normalize`.
- **File > Export > Stems…** asks for a folder (on the tablet: a name for
  a new folder) and writes one file per track into it, `01 Lead.flac`,
  `02 Bass.flac` and so on, in the last audio export's format (the menu
  item names it: *Stems (FLAC)…*). Each stem is the song with that track
  soloed, with its own share of the reverb and the chorus, and every stem
  is as long as the whole mix (its tail included), so they line up at zero
  in any editor and add up to the mix. Muted tracks are skipped (with a
  solo on, the tracks not soloed), and the status line names them.
  Normalise gives every stem the one gain that puts the full mix at
  −1 dBFS, so the stems still add up to the normalised mix. The master
  limiter acts on the sum and cannot be split, so the stems are written
  without it: where the limiter worked (a mix pushed past full scale with
  `master:`) the sum of the stems is louder there than the mix export.
  `retromusiclab song.score --stems DIR --format flac` does the same
  headless.
- **File > Export > NSF (NES music)** writes the NES tracks as an NSF file
  for NES music players and the console, looping from the start. It plays
  what Hardware accurate plays (echoes, section sounds and transpose,
  swing, volume automation, tempo changes and repeats included) and
  carries DPCM samples when they fit in 16 KB at `$C000`. General MIDI
  tracks, other chips, 7-bit PCM and reverb and chorus are left out; the
  status bar names what was. `retromusiclab song.score --nsf out.nsf` does the same headless.

## Sound output and MIDI out

Setup tab > Output decides where sound goes, for the whole app: **Speakers
(this device)**, the default, or a **MIDI device** (each MIDI output port
is a row; tap one). With a device chosen, everything plays on it: every
track during playback, the keys, the pads and the notes from a MIDI
keyboard, each track on its own MIDI channel. The app's own synths stay
quiet, unless *Also play on the speakers* (under the chosen device) is
on; then you hear both. The metronome click always plays here. The status
bar shows `→ MIDI` while sound goes to a device (hover for its name, click
for the Setup tab), and every change says where sound goes now ("Sound
output: DOREMiDi-FFA4 MIDI 1").

How tracks map onto the device:

- **Channels**: each track keeps its own channel when no earlier track
  took it, else gets the next free one of 1–9 and 11–16. Drums (a GM drum
  track, any drum kit, a noise or DMC voice) share channel 10. MIDI has one
  volume and one pan per channel, so on a shared channel the first track's
  set them: the others' volume goes into their velocities and their pan
  is not sent. Check song names each such track (info), and the Channels
  tab marks its notes "MIDI ch 10 shared".
- **Programs**: a General MIDI track sends its program. A chip track sends
  the track's program when it has one, else the nearest GM program to its
  voice: pulse 80 (Lead 1 square), NES triangle 38 (Synth Bass 1), Game Boy
  wave 81 (Lead 2 saw), SID by waveform (saw 81, pulse 80, triangle 38),
  POKEY 80, samples 0 (piano). A section's sound swap changes the program
  for its bars.
  A sound's own **Program** (`gm=`, Sound tab > On a MIDI device) beats
  both.
- **Drums**: a drum kit plays each pad's own key on channel 10, a sound
  with a **Drum** (`gmkey=`) plays that drum for every note, and a noise
  sound written at pitches on an ordinary track plays a ladder: below C3 a
  kick (36), C3–B3 a snare (38), C4–B4 a closed hat (42), C5–B5 an open hat
  (46), C6 and up a crash (49). A section that swaps a melodic track to a
  percussion sound plays those drums on channel 10 for its bars (the
  track's volume goes into their velocity), then the track's own channel
  again.
- **Arpeggios** (`arp=` on a note or on the sound, as in *Arp chord*) step
  on the device as on the chip: each step's key is released and the next
  one played, at the note's `arpspeed=` or else the sound's.
- **Volume and pan**: notes keep the velocity they are written with; the
  track's volume slider is CC 7 (100 at the default) and its volume lane
  moves CC 7 while it plays; the track's pan is CC 10 and its pan lane
  moves it. A lane sends only when its value changes. A track that shares
  its channel with an earlier one (drums on 10) folds its volume into the
  velocity instead.
- Program, bank, volume, pan and the pitch bend range go out when playback
  starts, when the device becomes the output, and when a track's sound
  changes. A note's `slide=` goes out as pitch bend, vibrato as the mod
  wheel (CC 1); the wheels and a MIDI keyboard's controllers go to the
  track's channel. Stop, Esc and changing the output send all-notes-off on
  every channel used.
- **Timing with both**: with *Also play on the speakers* on, the device
  waits one audio buffer (Setup > Output > Device delay: *auto*, a few
  milliseconds) so it lines up with the speakers, which hear every block
  a buffer after it is computed. *custom* sets the wait in milliseconds
  (0 to 250; 0 sends at once): raise it when the speakers add latency of
  their own (PipeWire, Bluetooth) and the synth still plays first. Saved
  as `device_delay=auto|<ms>` in the settings. The device alone
  is never delayed. Notes inside a block go out at their own moment, not
  all at the block's start.

If the device is unplugged (or not there when the app starts), sound plays
on the speakers and Setup says "DOREMiDi (not found), playing here"; it
comes back on its own when the device does, with its channels set up
again. On Linux the app hears devices come and go from the ALSA sequencer
at once (and refreshes the port lists, reopening a chosen MIDI input that
returns); where that is not available it looks every two seconds. `--midi-out NAME` makes a
device the output for one run without changing the saved choice
(`retromusiclab --demo gm --midi-out DOREMiDi`).

Songs made before this keep their `midi=out` sounds: the track plays on the
channel and program they name when a device is the output, and on the
SoundFont otherwise. The checker lists them as an Info line.

## The Setup tab

The right panel's fourth tab holds what belongs to the app rather than
the song, and is not saved in it: **Output** (above; the audio line with
the sample rate, buffer, load and driver; on Android the audio engine
pair), **Input** (the MIDI input port, channel 10 plays the drum track,
pitch bend range, the virtual port), **SoundFont** (the one in use, Load…)
and **Agent (MCP)** (the server's address). The Song tab keeps what the
`.score` file saves: title, swing, tempo changes, default chip, Hardware
accurate, plus the chips in use and the edit history.

## Settings and display

Settings live in `~/.config/retromusiclab/settings` (sound output and MIDI ports, grid,
metronome, velocity, octave, SoundFont path, recent files, pad banks, which
dock tab is open), next to the autosave folder, instrument presets and templates.
The app was called Chipsmith before: on the first start under the new name,
`~/.config/chipsmith` is copied to `~/.config/retromusiclab` (the status bar
says so; the old folder stays). The UI follows the screen's DPI; `--scale 2`, `--size
1920x1080` and Ctrl+= / Ctrl+- / Ctrl+0 change it. The View menu holds the
keyboard strip, wheels, pads, channels, Check song, big piano keys,
oscilloscope, hints, ghost notes, the volume and pan lanes, scale row shading and
Follow. Pads, Channels and Check song are the tabs of one dock above the
piano; View decides which tabs are there. A tab shows its body and keeps
its own height: drag the dock's top edge to resize Pads or Channels, Check
song is as tall as its list, up to five lines. Tap the active tab (or the
▾ at the left of the row) to collapse the dock to its tab row and any tab
to bring it back; ✕ at the right hides the active tab (View shows it
again). The dock takes at most 65 % of the space between the transport and
the piano, so the roll or grid always keeps a third of it; in a window too
short for a tab, its body scrolls.

## Keyboard shortcuts

Space play / stop · Home / End start / last bar · Ctrl+R record · Ctrl+L
loop · Ctrl+M metronome · Ctrl+T Snap time · Ctrl+K Snap key · Ctrl+H chord mode · Ctrl+E step
entry · Tab roll / grid · Ctrl+S save · Ctrl+O open · Ctrl+Z / Ctrl+Y undo /
redo · Ctrl+A select all · Ctrl+C / Ctrl+X / Ctrl+V copy, cut, paste ·
Ctrl+Shift+V paste after the track · Ctrl+D duplicate · Ctrl+I sound picker · Ctrl+Shift+L loop the
selection · Delete remove · Arrows nudge (roll) or move the cursor (grid) ·
F2 / F3 velocity · PageUp / PageDown octave · Esc all notes off and clear the
selection · F1 the full list. Piano: `Z`–`/` from C3, `Q`–`]` from C4.
Numeric keypad: the pads (NumLock next bank, hold `+` / `-` for accent /
soft, Shift+pad repeats).

## Android tablets

The Android build (`../chipsmith-android`, its README covers building it)
is the same app on a touch screen: tap where a mouse clicks, long-press
where it right-clicks, two fingers to pinch and pan the roll, several
fingers on the big piano keys and the pads at once. Files open and save
through an in-app browser on the app's documents folder; File > Export >
Audio there has a button per format (FLAC and WAV: the MP3 and Vorbis
encoders are not in the Android build), and Stems names a new folder. MIDI in and out
work over USB OTG, with hot-plug. Sound goes out through AAudio, Android's
current audio API; Setup tab > Output > Audio engine switches to the older
OpenSL ES path at the next start, and the app falls back to it by itself if
AAudio cannot open. The Output section names the engine in use.

## Coding agents

`skills/retromusiclab-score/` is a Claude Code skill that teaches an agent the
`.score` format, each chip's parameters and kits, the `--check` validator
and the MCP workflow; `scripts/install-skill.sh` installs it. While the app
runs it serves MCP at `http://127.0.0.1:7878/mcp` (Help > About shows the
address; `--no-mcp` turns it off): `claude mcp add --transport http
retromusiclab http://127.0.0.1:7878/mcp` lets the agent read and edit the open
song, with every change on the undo stack (tools: `docs/mcp-tools.md`).

## Command line

```sh
retromusiclab song.score                # or song.mid; --play starts playing
retromusiclab --demo nes                # a demo per chip: nes gameboy c64 atari gm
retromusiclab --tutorial jam            # start a tutorial: first-beat melody jam accompany arrange form sound mix
retromusiclab --midi-in all --midi-out NAME  # MIDI in from every port, sound to a device (this run)
retromusiclab --scale 2 --size 1920x1080    # UI scale and window size (points)
retromusiclab --pads --grid             # open with the pads / the grid
retromusiclab --mixer                   # open with the mixer
retromusiclab --no-mcp                  # without the MCP server
```

Headless, no window or audio device:

```sh
retromusiclab song.score --check        # validate; exit 1 on errors
retromusiclab song.score --check --all  # ... listing every out-of-key note
retromusiclab song.score --render out.wav [--seconds N] [--normalize]
retromusiclab song.score --render out.flac --bits 24   # the extension picks: .wav .flac .mp3 .ogg
retromusiclab song.score --render out.mp3 --quality best  # low|standard|best (MP3 V5/V2/V0, OGG q3/q5/q8)
retromusiclab song.score --stems DIR --format flac [--normalize]  # one file per playing track
retromusiclab song.score --nsf out.nsf  # NES tracks as an NSF
retromusiclab song.score --export-midi out.mid  # a MIDI file, as Export > MIDI file
retromusiclab song.mid --save song.score    # convert (MIDI to score)
retromusiclab song.score --save out.mid     # convert (the extension picks: .mid/.midi is MIDI)
retromusiclab --demo c64 --save demo.score  # write a demo to study
```

An unknown extension is an error that lists the known ones; a format the
build has no encoder for (MP3 and OGG on Android) says so. `--bits` (16 or
24) sets WAV and FLAC, `--quality` MP3 and OGG; `--normalize` puts the peak
at −1 dBFS (stems: all by the full mix's gain).

`--screenshot out.ppm [--frames N]` renders N frames (default 30), writes
the window as a PPM and quits. `--picker song|gm|chips|samples|presets|advanced`
opens the sound picker on that category, for screenshots of it.
`RML_TUTORIAL_STEP=<n>` with `--tutorial id` opens the tutorial at step
*n* (from 1), running each earlier step's preparation (selecting a track,
a tab, the loop) but not doing the steps; `RML_ROLL_ZOOM=<points per beat>`
sets the roll's zoom.

## For developers

```
crates/score    .score v2 model, parser/writer, MIDI import/export, sounding notes
crates/sf2      SoundFont synth wrapper
crates/chips    chip cores, the rack, samples, the NSF builder
crates/engine   sequencer, playable snapshot, document + undo, arrange, NSF export
crates/mcp      MCP server
app/            SDL2 + egui application (also linked by the Android build)
tests/scores    conformance corpus (must round-trip text and MIDI)
docs/           format, tool and plan documents
```

`cargo test` runs the tests; `scripts/ci.sh` runs what CI runs (tests,
clippy, the release build, `--check` on the example scores, the Android lib
check). `RML_FRAME_STATS=1` prints the UI's CPU time per frame
(building the shapes, of which the piano roll, tessellating, painting, and
the number of meshes, each one GL draw) every second and at exit, with vsync
off; `--frames N` without `--screenshot` quits after N frames. Every run
prints `startup:` lines to stderr (window, first frame, SoundFont ready on
its thread). `crates/engine/tests/audio_thread.rs` proves the audio callback
allocates, frees and blocks on nothing; the rules are at the top of
`crates/engine/src/sequencer.rs`.
