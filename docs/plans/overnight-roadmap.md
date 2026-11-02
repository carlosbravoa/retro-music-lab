# Overnight roadmap run: ground rules for every wave

Written 2026-11-02. Carlos asked for the rest of the roadmap to be built in
one unattended overnight run, one Opus agent per wave, driven and reviewed by
the session that wrote these briefs. Every wave brief in this directory that
starts with `wave-` points here. Read `docs/plans/usability-wave-1.md`
"Ground rules" and "How the pieces fit today" first; what follows amends it.

## Unattended means

- **Never ask a question.** Decide, write the decision in the final report.
  If an item cannot be finished, finish the others and say what was left.
- **No sound.** Carlos is asleep next to this machine. Every launch of the
  app, including `--play`, `--screenshot` and `--tutorial`, runs with
  `SDL_AUDIODRIVER=dummy` in the environment. Audio checks use
  `chipsmith --render out.wav song.score` (prints peak, rms and chip units)
  and read the WAV with Python, never a speaker. Tests never open a device.
- **Never touch the tablet.** Do not run `adb` for any reason. The Android
  check is `cargo check -p chipsmith --lib --target aarch64-linux-android`
  and `cargo clippy -p chipsmith --lib --target aarch64-linux-android -- -D
  warnings`; at the end of the wave also `cd ~/extended/devel/chipsmith-android
  && ./gradlew assembleRelease -q` (builds, does not install). If the APK
  build fails for an environment reason unrelated to your change, say so.
- **No sudo, no package installs on the host, no git push, no `git clean`,
  no `cargo clean`, no new target directories.** The disk has about 12 GB
  free; check `df -h .` before anything that writes a lot and stop that item
  if free space drops under 5 GB.
- **Do not use the running app's MCP server**; it is not running.

## Scope is now the whole workspace

Unlike wave 1, every crate may change, including `crates/score` (format),
`crates/engine` (sequencer, playable), `crates/chips` (cores, rack) and
`crates/mcp`. The rules that protect them:

- **Format changes are additive.** Every file the parser accepted yesterday
  parses the same today; new blocks and keys are optional; unknown ones are
  still preserved on round trip. `docs/score-format-v2.md`, the copy in
  `skills/chipsmith-score/score-format-v2.md` and `skills/chipsmith-score/SKILL.md`
  are updated in the same commit as the parser, with an example file in
  `skills/chipsmith-score/examples/` when a feature is musically useful.
  Run `chipsmith --check` on every file under `skills/chipsmith-score/examples`
  and the round-trip tests in `crates/score` after any format change.
- **The audio callback never allocates, locks or blocks.** New state reaches
  it through `Command`s and `Arc<Playable>` swaps; shared readings use
  `try_lock` as `Status::scope` and `Status::voices` do. Precompute in
  `Playable::from_song` (main thread) rather than in the callback. Rack
  rules from `rack.rs` stand: units summed linearly, peak limiter last,
  `poly_limit(accurate)` governs allocation.
- **MCP tools** that expose a new song feature get documented in
  `docs/mcp-tools.md` and `skills/chipsmith-score/mcp.md`.
- **Help and README.** Every new user-facing action appears in the F1 list
  (`app/src/ui.rs`) and in `README.md`; the Android README in
  `~/extended/devel/chipsmith-android/README.md` gets the touch behaviour.
- **Touch first.** Every new interaction has a touch answer decided by
  `crate::platform::touch_first()` (hit targets at least 28 pt, long-press
  menus, no hover-only information). Verify layouts with
  `SDL_AUDIODRIVER=dummy ./target/release/chipsmith --demo nes --no-mcp
  --size 1280x800 --frames 3 --screenshot out.ppm` (desktop) and
  `--scale 2 --size 1056x660` (tablet proportions), converting with Python
  PIL and looking at the PNG. Settings for UI states live in a scratch
  `XDG_CONFIG_HOME` so your runs do not touch Carlos's settings file.
- **Every item ends with** `cargo test --workspace`, `cargo clippy
  --workspace --all-targets -- -D warnings`, `cargo build --release`, the
  Android `cargo check`, and one commit with the trailer lines from wave 1.
- **Final report** as in wave 1: commits, left out and why, decisions where
  the brief was open, what the brief got wrong, and a "what to try" list for
  Carlos, who tests on the desktop and the tablet tomorrow morning. Append
  the report to the wave's brief file under `## Report` in a last commit.
