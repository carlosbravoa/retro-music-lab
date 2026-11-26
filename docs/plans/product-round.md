# Product round: ground rules for waves O to S

Written 2026-11-26. Carlos asked what separates Retro Music Lab from a full
product and chose four areas to build now (publication waits until the
product is finished): export and save fidelity (wave O), reverb, master
gain and a mixer (wave P), compressed audio export and stems (wave Q), more
scales, per-section keys and an arrangement play order (wave R), and
time-signature changes (wave S). The waves run one after the other on
`main`; each brief is `docs/plans/wave-<letter>-*.md` and starts by
pointing here.

Read `docs/plans/overnight-roadmap.md` first: its rules stand (never ask,
decide and report; no sound; never adb, never the Android repo, no APK
build; no sudo, no package installs on the host, no git push, no `git
clean`, no `cargo clean`, no new target directories; additive format
changes; the audio callback never allocates, locks or blocks; touch first;
every user-facing action in the F1 list, the manual and the README).
The names in that file are old: the binary is `retromusiclab`, the crate
`retromusiclab`, the skill folder `skills/retromusiclab-score/`, the
environment prefix `RML_`. What follows amends it.

## Amendments

- **Silent runs.** Every launch of the app has `SDL_AUDIODRIVER=dummy` and
  a scratch `XDG_CONFIG_HOME`. Audio is checked with `--render` and Python
  reading the file, never a speaker. Never open a real MIDI port (the
  DOREMiDi is wired to a real synth); tests use the in-memory sinks the
  existing device tests use.
- **Do not use the snap.** `/snap/bin/retro-music-lab` is an old build and
  cannot read `/tmp`. Use `./target/release/retromusiclab`. Do not run
  `snapcraft`; when a wave adds a build dependency, update
  `snap/snapcraft.yaml` and `docs/packaging.md` by reading them, and say in
  the report that the snap build is untested.
- **Crates.** crates.io is reachable. A new dependency must be MIT, Apache,
  BSD, ISC, zlib or LGPL (LGPL only for an encoder library, named in
  `docs/licenses.md`), pure Rust when one exists that works, otherwise C
  sources vendored by the crate and built by `cc`. Never a library that
  must be installed on the host. CI runs the Android lib check with no NDK
  (`cargo check -p retromusiclab --lib --target aarch64-linux-android`), so
  a crate whose build script compiles C is behind
  `cfg(not(target_os = "android"))` unless that check still passes.
- **Disk.** About 26 GB free; stop an item if it drops under 8 GB.
- **Git.** Commit on `main`, one commit per logical step, `git add` by
  file name (never `-A` or `.`: `docs/format-report-fugue.md` and
  `skills/gm-composer/` are untracked on purpose and stay that way). Every
  commit message ends with these two lines:

  ```
  Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_018TWASXJHyPiGJBUGwJ1T7M
  ```

- **The format has three copies of its spec**: `docs/score-format-v2.md`,
  `skills/retromusiclab-score/score-format-v2.md` and the summary in
  `skills/retromusiclab-score/SKILL.md` (with `chips.md` and `mcp.md`
  beside it). A format change updates all of them in the commit that
  changes the parser, with an example under
  `skills/retromusiclab-score/examples/` when the feature is musically
  useful. `tests/scores/` is the conformance corpus: add a file per new
  block or key.
- **Old files sound the same.** A song that does not use a new feature
  renders the same audio as before the wave. Prove it for the five demos
  and the example scores: render each with the binary built before your
  first commit and after your last, and compare the samples (say in the
  report when a difference is intended and why).
- **Real songs as probes.** `~/Music/*.score` holds Carlos's own pieces
  (read only; write nothing in `~/Music`). `fugue-in-g-minor.score` (flats,
  modulations, comments), `apex-overdrive.score` (echo, transpose, section
  repeats, 4046 notes) and the concertos are the files a change must not
  break: `--check` each before and after, and use them for the round-trip
  and export probes. `docs/format-report-fugue.md` is the report that
  found most of wave O and part of R.
- **Every item ends with** `cargo test --workspace`, `cargo clippy
  --workspace --all-targets -- -D warnings`, `cargo build --release -p
  retromusiclab`, the Android `cargo check` and `cargo clippy` for
  `aarch64-linux-android`, and for UI changes a screenshot at `--size
  1280x800` and at `--scale 2 --size 1056x660` that you look at
  (`--screenshot out.ppm`, PIL to PNG, in your scratch directory).
- **Manual screenshots.** A new view gets a picture in `docs/img/` taken
  with `--screenshot` at 1280x800, referenced from `docs/manual.md`.
- **Final report** appended to the wave's brief under `## Report` in a
  last commit: commits in order, what was left out and why, decisions
  where the brief was open, what the brief got wrong, and a "what to try"
  list Carlos can follow on the desktop and the tablet.
