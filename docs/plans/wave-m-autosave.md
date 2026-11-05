# Wave M: autosave and restore, no questions on close

Written 2026-11-04. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, never the Android repo, no
sudo, no git push, no `cargo clean`, decide instead of asking, commit per
logical step with the trailers in that file, append `## Report` here when
done). Never open a real MIDI port (no `--midi-out`, no `MidiOut::open`).
Do not build the APK.

## Why

Carlos (2026-11-04): "I can close the app and I have no idea what happened.
Did it save?" He chose the modern behaviour over a Save-changes dialog:
**the app autosaves continuously to a side file, never over the loaded
file, and when an autosave holds work that differs from the saved song, the
app starts with that song open.** Closing never asks.

What exists today (`app/src/ui.rs` `poll_autosave` / `autosave_now`,
`app/src/lib.rs` `save`, `load_song`, the start page around line 1070,
`app/src/crash.rs`, `app/src/library.rs` `autosave_path`): one slot,
`<config>/retromusiclab/autosave.score`, written every 120 s while the
document is dirty, on Android background and by the panic hook; nothing is
written on quit (`Event::Quit` and File > Quit both `break 'running`; the
code after the loop only saves settings); `App::save` deletes the slot,
`save_to` (Save as, Android, MCP `file_save`) does not; the start page shows
a "Recover unsaved work from N min ago" link that loads the slot as an
untitled song. So up to two minutes are lost on close and the user has to
notice the link.

## What to build

1. **One autosave slot per song**, in `<config>/retromusiclab/autosave/`
   (`library::autosave_dir()`; the old single `autosave.score` at the root
   is moved into the folder as an untitled slot on first start). A song
   with a path gets a slot named from the file stem plus a short hash of
   the canonical path (`neon-hearts-3f9a2c1b.score`) and a sidecar
   `<slot>.origin` holding the full path; a song with no path gets
   `untitled-<unix seconds>.score` (the seconds of its first autosave, kept
   for the document's life; at most 5 untitled slots, oldest deleted). The
   slot is written with `Document::text()` as today.

2. **When it is written.** About 3 s after the last edit (debounce on
   `doc.revision`, polled from the frame loop like `poll_autosave`), on
   quit through every `break 'running` and File > Quit (write before the
   loop exits, together with the settings), before the document is replaced
   by New / Open / a demo / Start jamming / a drop / MCP `song_replace`
   (synchronously, so nothing is lost), on Android background as today,
   and by the panic hook (which must follow the current slot path: make
   the recovery slot carry the path with the text, or share an
   `Arc<Mutex<Option<PathBuf>>>`). Keep the 120 s fallback. A clean
   document (`!dirty`) never writes; an empty song (no tracks) never
   writes.

3. **When it is deleted.** After a successful Save, Save as (`save_to`:
   today it leaks the slot), MCP `file_save`, and File > Revert to saved.
   Save as from an untitled song deletes the untitled slot. If a slot's
   text is byte-identical to the file it belongs to, it is deleted
   silently whenever it is looked at.

4. **Restore on start.** After settings are applied and before the CLI
   song handling in `run()` (`app.push_song(); if let Some(p) = arg_path`),
   when no song file, `--demo`, `--tutorial`, `--check`, `--render`,
   `--nsf` or `--save` was given on the command line: find the newest slot
   whose text differs from its origin file (or whose origin is gone, or
   which is untitled). Load it as the document with `path = origin` (None
   for untitled), `dirty = true`, so the app opens straight into the song
   instead of the start page, and the status bar says
   `Restored unsaved changes to <name> from 14:32 · Save keeps them, File > Revert to saved drops them`
   (`<name>` is the file name or "an untitled song"; the time is the slot's
   mtime, "yesterday 14:32" or the date when older). Other slots stay for
   later.

5. **Restore on open.** `App::open(path)` (File > Open, Open recent, a
   drop, the Android browser, the CLI song argument) checks for the slot
   of that path first; when it differs, the slot is loaded instead of the
   file, `dirty = true`, same status line. The file itself is untouched.

6. **File > Revert to saved** (new menu item under Save as, enabled when
   the document is dirty and has a path): reloads the file from disk,
   deletes the slot, status "Reverted to the saved file". A plain reload is
   fine, no undo step needed.

7. **Leftover slots.** The start page link becomes a list: one link per
   slot not restored, "Unsaved: neon-hearts.score, yesterday 14:32" or
   "Unsaved: untitled song, 3 days ago" (newest first, at most 5), each
   opening the slot as in item 5. The same entries appear at the bottom of
   File > Open recent under a separator. No other UI: closing the app never
   asks anything, on either platform. The title keeps its "•" while dirty.

8. **Settings `last_file`** is written as today; it is not used for the
   restore decision (the slots are).

9. **Tests** in `app/src/state_tests.rs` (follow its `XDG_CONFIG_HOME`
   scratch-folder precedent, or give `App` an `autosave_dir` field the
   tests point at a per-test folder, whichever keeps tests parallel-safe):
   an edit then a 3 s wait (poll with the clock, or expose the debounce
   as a method taking `Instant`) writes the slot; Save deletes it; Save as
   deletes it; an open of a song with a differing slot restores it dirty
   with the status line; an open with an identical slot loads the file
   clean and deletes the slot; the start-up restore picks the newest
   differing slot and skips identical ones; Revert reloads the file and
   deletes the slot; replacing the document writes the slot first;
   `crash::write_recovery` writes to the song's slot. The existing crash
   test is updated.

10. **Docs.** `docs/manual.md` "Saving and exporting" (replace the
    autosave paragraph: continuous autosave to a side file, automatic
    restore, Revert to saved, where the slots live); the F1 list if it
    mentions autosave; `README.md` if it does; the tutorial text if it
    does (`grep -rn -i "autosave\|recover" app/src docs README.md`). Do
    not touch the Android README (another repo).

11. **Silent checks.** `cargo test --workspace`, `cargo clippy --workspace
    --all-targets -- -D warnings`, `cargo build --release -p retromusiclab`,
    the Android lib check and clippy from the ground rules. Then a scripted
    run with a scratch `XDG_CONFIG_HOME`: start with `--demo nes
    --screenshot a.ppm --frames 40`, confirm no slot is written (clean
    document); write a slot by hand for an untitled song, start with no
    arguments and `--screenshot b.ppm`, and check the screenshot shows the
    roll with notes and the status line, not the start page. Also the
    tablet geometry `--scale 2 --size 1056x660` once.

## Decisions already taken

- No Save-changes dialog, anywhere. Carlos: "Classic behaviour is asking.
  A modern one is auto save (not overwriting the loaded file), and
  automatically load if an autosave is present"; "if there is an autosaved
  song that differs from the saved one (meaning that there is a work in
  progress), it should open with the song open."
- The loaded file is never written except by Save / Save as.
- `--screenshot` runs used for verification must keep working with a
  scratch `XDG_CONFIG_HOME` (the restore must not pick up slots from the
  user's real config in tests: tests never read the real folder).
