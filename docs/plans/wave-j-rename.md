# Wave J: Chipsmith becomes Retro Music Lab

Written 2026-11-04. Ground rules: `docs/plans/overnight-roadmap.md` (silent
runs with `SDL_AUDIODRIVER=dummy`, never adb, no sudo, no git push, decide
instead of asking, commit per logical step with the trailers in that file,
append `## Report` here when done). **Never open a real MIDI port** (a
hardware synth is wired to this PC).

**This wave may edit the Android repo** (`~/extended/devel/chipsmith-android`,
a separate git repo; commit there too, same trailers) and may run
`./gradlew assembleRelease -q` in it (slow, silent). Still no adb.

## Why

Carlos chose the name after a check of stores and trademarks: *"ok ok,
retro music lab"*. The app, its binary, package ids, docs and screenshots
all say Chipsmith today.

## The names

| Where | Now | New |
|---|---|---|
| Product, window title, start screen, About, docs | Chipsmith | **Retro Music Lab** |
| Binary, cargo package and lib (`app/Cargo.toml`), `cargo install` target | `chipsmith` | `retromusiclab` |
| Settings folder (`$XDG_CONFIG_HOME/...`) | `chipsmith` | `retromusiclab` |
| Environment variables | `CHIPSMITH_*` | `RML_*` (`RML_MCP_PORT`, `RML_MCP_TOKEN`, `RML_FRAME_STATS`, `RML_MIDI_LOG`, any others) |
| Virtual MIDI input port | `Chipsmith in` | `Retro Music Lab in` |
| MCP server name / `serverInfo.name` | `chipsmith` | `retromusiclab` |
| Snap name (`snap/snapcraft.yaml`, `docs/packaging.md`) | `chipsmith` | `retro-music-lab` |
| Desktop entry, icon names (`packaging/`) | chipsmith | retromusiclab |
| Skill (`skills/chipsmith-score/`, `scripts/install-skill.sh`) | `chipsmith-score` | `retromusiclab-score` (rename the folder, the SKILL.md name and every mention; the `.score` format name stays) |
| Android `applicationId` and `namespace` | `com.cbravo.chipsmith` | `com.cbravo.retromusiclab` |
| Android Java classes | `ChipsmithActivity`, `ChipsmithMidi` | `RetroMusicLabActivity`, `RetroMusicLabMidi` |
| Android `app_name`, logcat tag, JNI/CMake project and glue names, `rust/` crate (`chipsmith-android` → `retromusiclab-android`, exported `..._android_main`) | chipsmith | retromusiclab |
| Android repo README | Chipsmith | Retro Music Lab |

Not renamed: the repo directories (`retro-music-maker`, `chipsmith-android`)
and the GitHub remotes, which Carlos renames himself; the `.score` format;
`docs/plans/*.md` history (edit only this file); the git history.

## Details

- **Tagline** on the start screen: today "Retro music, made easy." under the
  big "Chipsmith". With the new name that repeats itself; use the name as
  the title and a tagline that names the palette, e.g. "NES, Game Boy, C64,
  Atari and MIDI, made easy." (your call on the exact words, short).
- **Settings migration** on the desktop: on start, if
  `$XDG_CONFIG_HOME/retromusiclab` does not exist and `.../chipsmith` does,
  copy it (settings, autosave, presets, whatever lives there) and say so
  once in the status bar. Tests keep using a scratch `XDG_CONFIG_HOME`.
- **Everything the user sees**: window title, About dialog, file dialog
  filters ("Chipsmith song"), tutorials, hints, status lines, `--help`,
  the MCP tool descriptions (`crates/mcp`), error messages, `docs/manual.md`,
  `README.md`, `SCOPE.md`, `docs/packaging.md`, `docs/mcp-tools.md`,
  `docs/licenses.md`, `docs/score-format-v2.md` and the skill copy, the CI
  workflow and `scripts/ci.sh`, the snap and desktop files. Grep both
  repos for `chipsmith` and `Chipsmith` (case-insensitive) when done; what
  remains must be the repo directory paths, plan history or git history.
- **Android**: the Java package directory moves with the classes; the
  manifest, `build.gradle`, `strings.xml`, CMake and the glue C file
  follow. The Rust host crate in `rust/` depends on the app crate by path
  with its new name. Keep `rust/Cargo.lock` consistent (it is modified in
  the working tree; commit it with this wave). The debug keystore pin in
  `build.gradle` stays. Build the release APK at the end and report its
  path and size.
- **Screenshots** in `docs/img/*.png` are retaken silently where the old
  name shows (the start screen and any title bar).
- **The Android autosave and songs** live in the old package's private
  folder; a new id means a fresh install. Note it in the report; the
  reviewer pulls the files before replacing the app.

## Verify

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
  warnings`, release build; `cargo check` for the Android target in the
  Android repo and the APK build.
- Silent screenshots: the start screen at 1280x800 and `--scale 2 --size
  1056x660`; the About dialog if it is reachable by flag, else skip.
- A settings-migration test (scratch `XDG_CONFIG_HOME` with a `chipsmith`
  folder, start, the new folder exists with the same files).
- `grep -ri chipsmith` over both repos, excluding `target`, `build`,
  `.git` and `docs/plans`, listed in the report with a reason per hit.

## Report

(append here)
