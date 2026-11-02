# Wave F: one obvious way to pick a track's sound

Rules: `docs/plans/overnight-roadmap.md` (silent app launches with
`SDL_AUDIODRIVER=dummy`, never run `adb`, no questions). Carlos tested the
tablet this morning and could not find how to change a track's instrument:
the entry points are a small dim text line under the track name
(`app/src/tracks_ui.rs`, the `sound_pick` menu), the combo at the top of the
Sound tab, and a collapsed "All sounds in this song" (`app/src/ui.rs`), and
the New sound menu hides "MIDI out (hardware synth)" among real sounds.
Goal: one picker, reached from an obvious button, that covers every kind of
sound, auditions before committing, and is finger-sized.

Orientation: `score::notes::gm_name` (128 GM names; family = program / 8,
the 16 GM families), `chips::presets` (chip instruments and kits,
`chip_display_name`), `app/src/library.rs` (user presets), the Sound tab and
its New sound menu in `app/src/ui.rs` (~1150–1330), `InstEditor::audition`
in `app/src/inst_editor.rs`, samples in `app/src/samples_ui.rs`, the track
row in `app/src/tracks_ui.rs`, `App::pad_track` for how a track is chosen.

## Item 1: the picker

`app/src/sound_picker.rs`: a modal `egui::Window` (centered, 80% of the
screen on touch, ~520x600 pt on desktop) opened for one track. Layout: a
search box at the top (filters every list by substring, case-insensitive),
a left column of categories, a right list of sounds, a bottom bar with the
chosen sound's name, "Audition" (plays a short phrase on that track through
the existing audition path; on touch also tap-to-audition on the list
item), "Use" and "Cancel". Categories, in this order:

1. **This song**: the song's instruments (name, kind, which tracks use it).
2. **General MIDI**: the 16 families as sub-headers (Piano, Chromatic
   percussion, Organ, Guitar, Bass, Strings, Ensemble, Brass, Reed, Pipe,
   Synth lead, Synth pad, Synth effects, Ethnic, Percussive, Sound effects),
   128 programs, plus "Drum kit" first for percussion tracks. Picking one on
   a GM track sets the track program (no new instrument) unless the track
   already has an sf2 instrument, in which case it edits that instrument's
   program when no other track shares it, else makes a new one.
3. **Chips**: NES, Game Boy, C64 SID, Atari POKEY, each with the preset
   sounds the Sound tab's New sound menu offers today (lead, bass, pluck,
   organ, pad, short, hit, drum kits), creating a new instrument.
4. **Samples**: WAV file… (desktop dialog, Android browser), Kit of WAVs,
   NES DMC, as the New sound menu does today.
5. **My presets**: `library::list_presets`, with delete on long-press /
   right-click.
6. **Advanced**: "MIDI out (hardware synth)", shown with its port state
   ("no port open: silent until you pick one in Song tab > Output") and a
   confirmation line before Use when no port is open.

Rows are 36 pt on touch, 24 on desktop; the current sound is highlighted;
Escape / Back / tapping outside cancels. Choosing applies one undo step
`"sound of Lead: Square lead"`. The selected track changes to the one
being edited. Tests (state level, in a `#[cfg(test)]` module): filtering,
the GM program path for shared vs. unshared instruments, the Advanced
confirmation flag, the undo label.

## Item 2: entry points

- Track row: replace the dim sound text with a framed button
  (`egui::Button`, full row width, the kind's short tag as a prefix:
  `GM`, `NES`, `GB`, `SID`, `POKEY`, `WAV`, `MIDI`) that opens the picker.
  Long-press / right-click on the row keeps the existing context menu, whose
  "Change sound…" also opens the picker.
- Sound tab: the combo at the top becomes a button "Change sound…" opening
  the picker; "+ New sound" stays for the editor power path but is a
  secondary button. "All sounds in this song" stays as is.
- Shortcut: `I` with a track selected (desktop, add to the F1 list).
- The first-beat tutorial and `hints.rs`: when a track is selected and the
  song is empty, the hint mentions the sound button.

## Item 3: docs

Manual section "Sounds" rewritten around the picker (one screenshot of it,
`docs/img/picker.png`), the Android README's touch line, F1, the
`skills/chipsmith-score/SKILL.md` MCP note is unchanged. Then the report
under `## Report` here, with a short "what to try".

## Report

Commits, in order (main, on top of 029207e):

- `45211b3` picker: one modal to choose a track's sound, with audition before use (item 1)
- `f355ed5` picker: the track's sound is a button that opens the picker, and so is Ctrl+I (item 2)
- `185e05e` docs: the manual's Sounds section is built around the sound picker (item 3)
- `200664b` picker: the tests listen to the audition preview and to Cancel (tests added after item 3)
- chipsmith-android `3e67882` docs: the sound picker on the tablet

Every commit passed `cargo test --workspace`, clippy `-D warnings`, `cargo
build --release` and the Android `cargo check`. `./gradlew assembleRelease
-q` builds (APK not installed, adb not run). `rust/Cargo.lock` in
chipsmith-android is still the old uncommitted change.

### Left out, and why

- **No audition for "WAV file…" or "NES DMC sample…".** There is no file
  until the dialog closes. Use closes the picker, then opens the file
  dialog (desktop) or the in-app browser (Android). The WAV import keeps its
  own undo label (`import sample kick`), and the DMC sample takes two steps
  (the sound, then its file), as before.
- **Touch layout not seen.** `touch_first()` is Android-only, so desktop
  screenshots show the desktop sizes (520x600, 24 pt rows) even at 1056x660.
  The touch sizes (80 % of the screen, 36 pt rows, 110 pt buttons) are
  untested until Carlos opens it on the tablet.
- **README.md unchanged.** Since wave C, features are documented in
  `docs/manual.md`. The manual, F1 and the Android README cover the picker.

### Decisions where the brief was open

- **Audition plays the real thing.** The old audition plays one note with
  the track's current sound, so it cannot play a sound that is not in the
  song yet. The picker builds a preview: the song with the choice applied,
  sent to the engine with the document's samples
  (`Document::playable_of`, new). It is not an edit and nothing goes on the
  undo stack. Closing the picker puts the document's song back. The phrase
  is C4 E4 G4 C5, 220 ms apart, or kick, hat, snare, hat for kits and GM
  drums. If the song is playing, the phrase plays over it with the new
  sound.
- **`egui::Modal`, not `egui::Window`.** It has the backdrop, Escape and
  click-outside closing built in. Esc in `key_down` and Android Back also
  cancel. A finger that lands while the picker is open no longer reaches
  the piano or pads: the on-screen piano reads SDL finger events directly,
  so without this guard, tapping Use over the piano would have played a
  note.
- **Search** looks through every category at once. The right list groups
  the matches as "Category · group", and the left column shows a count per
  category. Clicking a category clears the search.
- **Opening category**: General MIDI when the track has no instrument,
  otherwise This song. The current sound is marked `●` in orange and
  scrolled into view, so the marker does not depend on colour alone. A chip
  template or preset counts as current when its params equal the track's
  instrument params.
- **Click vs. tap**: on the desktop, a click chooses and a double-click
  uses. On touch, a tap chooses and auditions. Use on the sound the track
  already has makes no undo step; the status bar says "Lead already plays
  …".
- **GM rule details**:
  - A program on a SoundFont instrument that no other track uses also
    renames the instrument after the program, so the track row does not
    keep showing the old name.
  - A melodic program on a drum track moves the track to a free melodic
    channel, because channel 10 always plays drums.
  - A GM program on a chip track drops the track's instrument. The chip
    sound stays in the song, unused.
- **New chip sounds are named after the template** ("Pluck", "Lead 50%"),
  not lowercased as + New sound names them. The track row shows the kind
  tag next to the name, so you can tell NES "Lead 50%" from GB "Lead 50%".
- **Confirmation**: the first Use on MIDI out with no port shows a warning
  line and turns the button into "Use anyway". Choosing another row clears
  it (`PickerState::confirm_silent`).
- **Shortcut is Ctrl+I.** Plain `I` is a piano key: the upper row plays
  C4 and up.
- **Sound tab**: the tag and name of the sound, an orange "Change sound…"
  button, and "+ New sound" kept as a small dim menu with its old contents.
  The GM Program combo stays.
- **Hint**: when a track is selected and the whole song has no notes, the
  hint points at the sound button. The first-beat tutorial's step 2 and
  the "Shape a sound" tutorial's template and preset steps now point at
  the button and the picker. A touch text was added for the template step.
- **Screenshot hook**: `--picker song|gm|chips|samples|presets|advanced`
  opens the picker on the selected track at that category. It is
  documented in `--help` and in the manual's Command line section, and was
  kept because it is the only way to show the picker headless.

### What the brief got wrong about the code

- `I` is a piano key (`keys.rs` upper row), so it cannot be the shortcut
  alone.
- `InstEditor::audition` is `App::audition`. It plays one note for 600 ms
  on whatever the engine has for that track, so it could not audition a
  sound before Use without a preview song.
- The Sound tab's New sound menu has templates per chip (Lead 50%, Pluck,
  Arp chord, Bass (triangle), Wave organ, Tri pad, Noise, Drum kit…).
  "lead, pluck, bass, organ, pad, short, hit" are the editor's *envelope*
  presets, not sounds. The picker lists the templates.
- The track row's context menu already had "Change sound…", but it only
  opened the Sound tab.
- "Verify at `--scale 1 --size 1056x660`" does not show touch sizes on a
  desktop (see Left out).

### What to try (tablet first)

1. Tap the button under Lead's name (`NES lead`): the picker fills most of
   the screen. Tap a few chip sounds and listen to the phrase on each. Tap
   Cancel: Lead sounds as before, and Edit > Undo has nothing new.
2. General MIDI > Strings > a program, then Use: the track row says
   `GM <program>`, and undo says "sound of Lead: …".
3. In a GM demo song, give two tracks the same SoundFont sound (This
   song), then pick another program on one of them. Only that track
   changes.
4. Drums track: General MIDI shows Drum kit first. Chips > NES > Drum kit,
   then Use.
5. Type `bass` in the search: matches come from GM, Chips and your presets,
   with counts in the left column.
6. Advanced > MIDI out with no port: Use shows the warning and "Use
   anyway".
7. Back button and a tap outside the picker both cancel. Check that
   tapping Use over the piano area plays no note.
8. Press ▶, open the picker and audition while the song plays: the new
   sound plays in context, and the song keeps its old sound after Cancel.
9. Desktop: Ctrl+I on the selected track, double-click a sound, Esc.
