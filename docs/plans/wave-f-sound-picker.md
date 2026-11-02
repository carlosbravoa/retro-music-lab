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
