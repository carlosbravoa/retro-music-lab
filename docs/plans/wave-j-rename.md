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

Wave J done in both repos. All launches used `SDL_AUDIODRIVER=dummy` with a
scratch `XDG_CONFIG_HOME`; no adb, no `--midi-out`, no real MIDI port opened.

### Commits

retro-music-maker:
- `e41e074` rename: Chipsmith becomes Retro Music Lab (code, crates, MCP,
  docs, skill folder, snap, packaging, CI)
- `fa94737` settings: copy ~/.config/chipsmith on the first start; a tagline
  that names the chips
- `efec6f0` docs: the start page screenshot says Retro Music Lab
- this report

chipsmith-android:
- `f5373da` rename: Chipsmith becomes Retro Music Lab (applicationId,
  namespace, Java package and classes, glue C file and JNI names, CMake,
  strings, `rust/` crate, `rust/Cargo.lock` including the pending change,
  README)

### What changed

- Package, lib and binary `retromusiclab` (`cargo install --path app` puts
  `retromusiclab` in `~/.cargo/bin`). CI and `scripts/ci.sh` use
  `-p retromusiclab` and `target/release/retromusiclab`.
- Environment variables: `RML_MCP_PORT`, `RML_MCP_TOKEN`, `RML_FRAME_STATS`,
  `RML_FPS_LOG`, `RML_MIDI_LOG`, `RML_SF2`, `RML_FONTS`, `RML_DOCS` (the
  last three are set by the Android host) and `RML_REPO` (skill script).
  The old `CHIPSMITH_*` names are not read any more.
- Virtual MIDI input `Retro Music Lab in`; ALSA client names
  `retromusiclab`, `retromusiclab-probe`, `retromusiclab-hotplug`; the
  own-port filter skips names starting with `retromusiclab` or the virtual
  port name.
- MCP: `serverInfo.name` `retromusiclab`, the struct `RetroMusicLabServer`,
  resources `retromusiclab://song` and `retromusiclab://info`, the bearer
  realm, the instructions text. Register with
  `claude mcp add --transport http retromusiclab http://127.0.0.1:7878/mcp`.
- Snap `retro-music-lab` (app `retro-music-lab`, so the command is
  `retro-music-lab`; the binary inside is `bin/retromusiclab`);
  `snap/gui/retro-music-lab.desktop|png` (snapd wants the desktop file named
  after the app). `packaging/retromusiclab.desktop`, `retromusiclab.png`,
  `retromusiclab-256.png`.
- Skill `skills/retromusiclab-score/` (SKILL.md name `retromusiclab-score`,
  `scripts/retromusiclab.sh`); `scripts/install-skill.sh` installs it to
  `~/.claude/skills/retromusiclab-score`.
- The NSF artist field is "Retro Music Lab" (15 bytes, fits the 32-byte
  field; the test checks the new bytes).
- Start page: title "Retro Music Lab", tagline "NES, Game Boy, C64, Atari
  and MIDI, made easy." About: "A music maker with NES, Game Boy, ..."
- Settings migration (`library::migrate_old_config`, called in `run()`
  before the settings load): when `$XDG_CONFIG_HOME/retromusiclab` is
  missing and `.../chipsmith` is a folder, the whole tree is copied
  (settings, autosave, instruments, templates, anything else), the old
  folder is kept, stderr and the status bar say
  "Settings and library copied from <old> (N files)". The status line is
  set after "Loading SoundFont…", so it shows until the SoundFont is ready.
  Unit test `library::migrate_tests::old_chipsmith_folder_is_copied_once`
  (copy, second start does nothing, no old folder does nothing); end to
  end: a scratch home with `chipsmith/settings` and
  `chipsmith/instruments/a.inst` started the release binary, which printed
  the message, showed it in the status bar and left both files under
  `retromusiclab/`. The manual's Settings section mentions it.
- Android: `com.cbravo.retromusiclab`, `RetroMusicLabActivity`,
  `RetroMusicLabMidi`, `app/jni/src/retromusiclab_glue.c`, logcat tag
  `retromusiclab`, CMake project and `libretromusiclab_android.a`, crate
  `retromusiclab-android` exporting `retromusiclab_android_main`,
  `rootProject.name = 'RetroMusicLab'` (no spaces in the Gradle project
  name), app_name "Retro Music Lab". The SDL AAudio patch comments say
  Retro Music Lab. Keystore pin unchanged.

### Checks

- `cargo test --workspace`: 257 passed, 0 failed.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo build --release`: ok (`target/release/retromusiclab`).
- `cargo check` and `cargo clippy -D warnings` for
  `-p retromusiclab --lib --target aarch64-linux-android`: clean; `cargo
  check --release --target aarch64-linux-android` in `chipsmith-android/rust`:
  clean.
- `--check` on every `skills/retromusiclab-score/examples/*.score`: all ok.
- APK: `./gradlew assembleRelease -q` ok,
  `~/extended/devel/chipsmith-android/app/build/outputs/apk/release/app-release.apk`,
  31,062,861 bytes (29.6 MiB). `output-metadata.json` says
  `com.cbravo.retromusiclab`; `libmain.so` exports
  `Java_com_cbravo_retromusiclab_RetroMusicLabActivity_*` and has no
  undefined `chipsmith*` symbols; the dex has only
  `com/cbravo/retromusiclab/` classes.
- Screenshots: start page at 1280x800 and at `--scale 2 --size 1056x660`
  both show the new title and tagline, nothing clipped. Only
  `docs/img/welcome.png` showed the old name; it was retaken (with
  `SDL_VIDEODRIVER=wayland` so the desktop pointer does not hover a
  tutorial link, after 200 frames so the SoundFont is ready). The other
  seven images show the song name in the menu bar, never the app name, so
  they stay. The About dialog has no flag; skipped.

### `grep -rni chipsmith` (excluding target, build, .git, docs/plans, .gradle, .cxx)

retro-music-maker:
- `Cargo.toml:9`, `app/src/ui.rs:1665` (About link),
  `app/src/tutorial.rs:31` (manual URL): `github.com/carlosbravoa/chipsmith`,
  the current GitHub repo. Left as is because Carlos renames the remote
  himself; GitHub redirects the old URL after a rename, so these keep working
  either way. Change them once the new repo name is known.
- `README.md:39`, `docs/manual.md:503`, `app/src/main.rs:2`,
  `app/src/lib.rs:5`, `app/src/midi.rs:315`, `app/src/platform.rs:4`:
  `../chipsmith-android`, the Android repo directory (not renamed).
- `app/src/library.rs:18,27,146,149`, `app/src/lib.rs:2252`,
  `docs/manual.md:472-473`: the settings migration, which has to name the
  old folder.

chipsmith-android:
- `README.md:12`: the repo directory at the top of the tree listing.
- `README.md:46,48`: the note about the old app id and where its songs are.
- `README.md:188`: `-avd chipsmith-tablet`, the name of the existing AVD on
  this machine (renaming it is outside the repo).
- Build products only (not in the grep's scope): the APK's `libmain.so`
  still contains the absolute build path `.../chipsmith-android/rust/target`
  and the GitHub URL.

### Decisions

- Snap app name equals the snap name (`retro-music-lab`) so users type
  `retro-music-lab`, not `retro-music-lab.retromusiclab`; the desktop entry
  in `snap/gui/` follows the app name as snapd expects. `packaging/` uses
  `retromusiclab` as the brief's table says.
- No compatibility fallback for `CHIPSMITH_*` env vars: the brief renames
  them, and a silent fallback would keep the old name alive.
- Migration copies rather than moves, so going back to an old build still
  finds its settings.
- Code-block comment columns in README/manual/SKILL.md were realigned where
  the longer binary name pushed them; a few long lines just keep two spaces.

### What the brief got wrong / notes

- Nothing blocking. The brief's table lists `RML_*` env vars; there were
  five more than the four named (`SF2`, `FONTS`, `DOCS`, `FPS_LOG`,
  `REPO`), all renamed.
- Outside both repos and not touched: the installed skill
  `~/.claude/skills/chipsmith-score` (run `scripts/install-skill.sh` for the
  new one, then delete the old folder), the Claude Code MCP registration
  named `chipsmith` (re-add as `retromusiclab`), the memory note that
  mentions `CHIPSMITH_MIDI_LOG` and `"Chipsmith in"` (now `RML_MIDI_LOG`,
  `"Retro Music Lab in"`), the old `target/release/chipsmith` binary and
  `~/.cargo/bin/chipsmith` if installed.
- **Android data:** the new id is a fresh install next to the old app. Pull
  the songs from `Android/data/com.cbravo.chipsmith/files` (and the autosave
  if wanted, which lives in the old app's private storage) before replacing
  the app; nothing migrates on the tablet.

### What to try

1. Desktop: `cargo run --release` with your real `~/.config/chipsmith`;
   the status bar should say the settings were copied; MIDI ports, recent
   files and presets should be as before. A second start says nothing.
2. Window title, start page tagline, Help > About.
3. `aconnect -l` shows `Retro Music Lab in`; `RML_MIDI_LOG=1` logs input.
4. MCP: `claude mcp add --transport http retromusiclab
   http://127.0.0.1:7878/mcp`, then `song_info` works.
5. Tablet: install the APK (new app "Retro Music Lab" next to Chipsmith),
   copy songs into `Android/data/com.cbravo.retromusiclab/files/`, check
   USB MIDI and logcat tag `retromusiclab`; then uninstall Chipsmith.

