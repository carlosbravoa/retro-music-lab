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

## Report

Commits, in order:

1. `app: continuous autosave to a slot per song, restored on start and on
   open, File > Revert to saved` (items 1-9: new `app/src/autosave.rs`,
   the crash hook following the slot, the start page and Open recent
   lists, Revert to saved, the tests).
2. `docs: the manual, README and F1 list say how autosave, restore and
   Revert to saved work` (item 10).
3. This report.

Tests: seven new or rewritten. In `app/src/state_tests.rs`:
`an_edit_is_autosaved_three_seconds_later_and_a_clean_song_never` (also the
same untitled slot reused, and the 120 s fallback under nonstop edits),
`save_and_save_as_delete_the_slot` (Save; Save as from untitled; Save as
from a path; sidecars go too), `opening_a_song_with_a_differing_slot_restores_the_changes`
(also "replacing the document writes the slot first", the status line, the
file untouched, and an identical slot deleted with the file opening clean),
`startup_restores_the_newest_differing_slot_and_skips_identical_ones`
(three slots with set mtimes: the newest identical one is deleted, the
changed one restores dirty with its path, the untitled one stays and is
then the only leftover, opened through `open_slot`),
`revert_to_saved_reloads_the_file_and_drops_the_slot`,
`old_single_autosave_moves_into_the_folder_and_untitled_slots_are_capped`.
In `crash.rs`, the panic test now opens a file, edits, panics in a thread
and checks the song's own slot and its `.origin`. App lib tests: 103 (97
before). `cargo test --workspace`, clippy `-D warnings`, the release build,
and the Android `cargo check` and clippy (target installed) are green.

Decisions where the brief was open:

- **Parallel-safe tests**: `App` has an `autosave: AutosaveState` whose
  `dir` is `None` by default, which turns autosave off; only `run()` sets
  it (to `<config>/retromusiclab/autosave`). Tests point it at a per-test
  folder under the temp dir; nothing touches `XDG_CONFIG_HOME`, and the
  older tests write no slots at all.
- **Debounce**: `poll_autosave_at(now)` (frame poll, `poll_autosave()`
  passes `Instant::now()`) records when `doc.revision` last changed and
  writes 3 s after that; the fallback writes when unwritten changes have
  been waiting 120 s, even if edits never pause. A slot is not rewritten
  for a revision it already holds, so a restored slot keeps its mtime (and
  its "from 14:32") until the next edit. Idle frames come at least every
  500 ms, so the write lands within about 3.5 s.
- **Writing before replacement** lives in `load_song` itself (every New,
  demo, template, Start jamming, start page card, MCP `file_open`, restore
  goes through it), plus `open()` before it looks for the target's slot,
  and MCP `song_replace` before `doc.replace`. `replace_document` is the
  same without the flush, used only by Revert.
- **Quit**: one `app.autosave_now()` after the loop, next to
  `save_settings()`; every `break 'running` (window close, File > Quit,
  `--frames`, `--screenshot`) reaches it.
- **Slot names**: stem sanitised to `[A-Za-z0-9_-]`, max 48 chars, plus
  32-bit FNV-1a of the canonical path as 8 hex digits (std's hasher is not
  promised stable across Rust versions). The sidecar holds the canonical
  path. Writes go through `<slot>.tmp` and a rename. An untitled slot's
  name is taken the first time it is needed, which is the first frame the
  song is dirty (the panic hook needs a target from then on), not the
  first debounced write.
- **"Identical"** means the same bytes, or the file loaded and written
  back by this version equals the slot text. Without the second rule a
  hand-formatted `.score` or a `.mid` edited and undone back to the start
  (still dirty) would come back as "unsaved changes".
- **Crash hook**: `RecoverySlot` now carries `Recovery { slot, origin,
  text }`, refreshed by `update_recovery` as before; `crash::install`
  lost its path argument; the hook writes through `autosave::write`.
- **Times**: `libc::localtime_r` (libc was already in the lock file; added
  as a direct dependency of the app). Status line: "from 14:32", "from
  yesterday 14:32", "from Nov 2 14:32", with the year when it differs.
  The lists use the same with "today 14:32" for today, so "Unsaved:
  untitled song, today 23:04" rather than "3 days ago" (one format for
  both places).
- **Restore at start** happens right after `push_song()` and before the
  CLI song, and is skipped when a song path, `--demo` or `--tutorial` is
  given (`--check/--save/--render/--nsf` return earlier anyway). Its status
  line is set again after "Loading SoundFont…" and the migration notice,
  which would otherwise replace it (`poll_soundfont` only replaces a
  "Loading SoundFont" line, so "SoundFont ready" does not hide it).
- **Unreadable slots** are skipped by the start-up restore (the next one is
  tried), stay on disk, and stay in the lists; clicking one says "Autosave
  … unreadable". Nothing deletes a slot it could not read.
- **Leftover lists** exclude the open document's slot, read the folder once
  and cache until a slot is written or deleted or the document changes.
- **MCP `file_open`** loads the file as before (no restore), so an agent
  gets what is on disk; the slot of that path stays as a leftover until an
  edit overwrites it or a Save deletes it.
- **Revert to saved** sits right under Save as, enabled when dirty with a
  path. It is a plain reload (no undo step), as the brief allowed.
- **Old `autosave.score`** is moved into the folder as
  `untitled-<its mtime>.score` before the hook is installed. Being
  untitled it counts as work in progress, so on the first start after this
  wave Carlos's real old backup (if one is there) opens by itself with
  "Restored unsaved changes to an untitled song from <its date>"; moving
  on to another song keeps it as a leftover. Delete
  `~/.config/retromusiclab/autosave/untitled-*.score` by hand if it is stale. I followed the brief rather than special-casing it.

Left out:

- No deletion UI for leftover slots (the brief asked for no other UI).
  An unwanted untitled slot goes away by itself when five newer untitled
  ones exist; a slot of a file goes when that file is opened and saved or
  reverted.
- No screenshot of the File > Open recent submenu (needs a click); the
  test covers the list it shows.

What the brief got wrong about the code:

- Nothing major. `library::autosave_path` had only the callers the brief
  named and is gone. The start page is only drawn while the song has no
  tracks, so with the restore in place it shows the "Unsaved:" links only
  when the restore found nothing it could load (verified with two
  unreadable slots); in normal use the leftovers are reached through
  File > Open recent.
- The full status line is wider than the status bar at 1280x800 (it ends
  in "drops th…") and at the tablet geometry it shows only "Restored
  unsaved changes to an untitled son…". I kept the brief's text; a
  shorter tablet wording is an easy follow-up.

Silent checks (scratch `XDG_CONFIG_HOME` in the scratchpad,
`SDL_AUDIODRIVER=dummy`, `--no-mcp`): `--demo nes --frames 40 --screenshot`
left only `settings` in the folder (no slot). A hand-written untitled slot
(`--demo c64 --save autosave/untitled-….score`, mtime 10:15), then no
arguments: the roll opens with the C64 demo's notes, the title "C64 (SID)
demo •", and the status bar "Restored unsaved changes to an untitled song
from 10:15 · Save keeps them, File > Revert to saved drops th…"; the slot's
mtime was unchanged after the run. Same at `--scale 2 --size 1056x660`.
A slot whose origin no longer exists restores with that path ("…to
neon-hearts.score from yesterday 23:04").

What to try:

- Open a song, change a few notes, wait a few seconds and close the window:
  no question. Start the app with no arguments: the song is back with its
  changes, the title has its "•", the status bar says restored from when.
  The `.score` on disk is still the old one (check with a text editor).
- File > Revert to saved: the changes go, the "•" goes, and the next start
  shows the start page.
- Change song A, then File > Open song B: no question. Open recent > A
  later: A comes back with its changes. Close the app with A and B both
  changed: the next start opens the one closed last; File > Open recent
  lists the other under the separator ("Unsaved: B.score, today 14:32").
- Make a new untitled song, play a few notes, close: it comes back
  untitled; Save as… puts it in a file and the side file goes.
- On the tablet: change something, press Home, swipe the app away, start
  it again: the song is back.
- Look in `~/.config/retromusiclab/autosave/`: one `.score` per song with
  unsaved work, plus `.origin` files naming the song.
