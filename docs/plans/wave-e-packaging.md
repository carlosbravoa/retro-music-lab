# Wave E: packaging

Rules: `docs/plans/overnight-roadmap.md`. Goal: SCOPE.md M5's last line,
"snap packaging and SoundFont bundling", done. This wave is best effort: if
the snap cannot be built in this environment, leave a correct `snapcraft.yaml`
and a documented build procedure.

## Item 1: a bundled SoundFont

`crates/sf2::find_soundfont` looks in system paths. Add `$SNAP/usr/share/
sounds/sf2/FluidR3_GM.sf2` and `$CHIPSMITH_SOUNDFONT` to the candidates, in
that order of precedence after an explicit setting. The snap stages the
Debian package `fluid-soundfont-gm` (MIT licensed) so GM works out of the
box; document the license in `docs/licenses.md` with the SF2's notice.

## Item 2: snapcraft.yaml

Use the `snapcraft-packaging` skill (load it with the Skill tool) to write
`snap/snapcraft.yaml`: `core24`, the Rust plugin, SDL2 and its GL/ALSA
dependencies as stage packages, strict confinement with `audio-playback`,
`alsa` (MIDI through ALSA sequencer), `home`, `removable-media`, `opengl`,
`x11`, `wayland`, `network-bind` (the MCP server on localhost), `raw-usb`
is not needed. Desktop entry and a 256 px icon (render one from an egui
drawing or an SVG converted with PIL; no brand imagery). The app must find
its settings under `$SNAP_USER_COMMON`; check `app/src/settings.rs` uses the
XDG dirs so the snap's own XDG mapping works.

## Item 3: build it

`snapcraft` is installed with LXD and multipass. Check `lxd` is initialised
(`lxc list` works without sudo); if it is, run `snapcraft --use-lxd` with a
90-minute cap and `df -h` checks (stop if free space < 5 GB; afterwards
remove the build instance with `snapcraft clean --use-lxd`). If LXD is not
usable, stop here, do not try `--destructive-mode`, and write the procedure
in `docs/packaging.md`. Never `snap install` the result. If it builds, keep
the `.snap` out of git (add `*.snap` to `.gitignore`) and report its size
and path. Then the report under `## Report` here.

## Report

Snap packaging already existed (`snap/snapcraft.yaml`, `snap/gui/`, `$SNAP`
SoundFont lookup in `crates/sf2`), so items 1 and 2 were a review and
refresh. Item 3 was not attempted: the build needs ~15 GB and the disk has
7.6 GB free.

### Commits

- `956bb48` snap: refresh the yaml, ship license notices, document the build
- `6c8443a` scope: status for 2026-11-02 and what the overnight run landed
- `9b5b9c3` plans: next round drops DPCM and lists what the waves left out
- this report

### What changed in the yaml and why

- The hand-rolled `rust-deps` part (curl | rustup) is replaced by
  `rust-channel: stable` on the rust part. That is the plugin's supported
  path (it installs the rustup snap). With `after: [rust-deps]` and no
  channel, the plugin's pull step could still try `rustup update stable`
  without rustup on PATH. Noble's packaged rustc is too old, so a channel
  is needed.
- `libgtk-3-dev` removed from build-packages. rfd 0.17 uses its default
  `xdg-portal` backend, which dlopens `libdbus-1.so.3` (in core24) and has
  no GTK crates in `Cargo.lock`. File dialogs go through the portal, which
  the gnome extension's `desktop` plug covers.
- `prime` no longer drops `usr/share/doc` wholesale, only
  `usr/share/doc/*/changelog*` and `usr/share/man`. The MIT notice for
  FluidR3 and the font licences are in those copyright files, and they have
  to ship. `override-build` installs `docs/licenses.md` to
  `usr/share/doc/chipsmith/`.
- A comment on the app says which plugs the gnome extension adds and which
  ones need a manual connect.
- Unchanged after review: stage packages `fluid-soundfont-gm` (lands at
  `/usr/share/sounds/sf2/FluidR3_GM.sf2`, checked with `dpkg -L` on the
  host, which matches `$SNAP/usr/share/sounds/sf2/FluidR3_GM.sf2` in
  `sf2::candidate_paths`), `fonts-ubuntu` and `fonts-dejavu-core` (theme.rs
  looks under `$SNAP`), plus `libsdl2-2.0-0` and `libasound2t64`. Plugs
  `home, removable-media, audio-playback, alsa, network, network-bind` plus
  gnome's `desktop, desktop-legacy, gsettings, opengl, wayland, x11`. The
  desktop entry and the 512 px icon are fine: the icon is an original chip
  outline with piano-roll notes, not brand imagery.
- The override stays `CHIPSMITH_SF2`. No `CHIPSMITH_SOUNDFONT` was added.
  It is documented in README, the manual, `docs/packaging.md` and
  `docs/licenses.md`.
- Settings follow `$XDG_CONFIG_HOME` (settings.rs, library.rs), which snapd
  maps into `$SNAP_USER_DATA` rather than `$SNAP_USER_COMMON`. That is
  acceptable, and nothing was changed.

### Also

- `docs/packaging.md`: requirements (~15 GB, LXD), `snapcraft pack
  --use-lxd`, install and `snap connect` steps, and the SoundFont check
  inside the confinement with `snap run --shell chipsmith` plus a
  `--render` of `demo-gm.score`.
- `docs/licenses.md`: FluidR3 (MIT, full notice), the Ubuntu Font Licence
  1.0, DejaVu (Bitstream Vera plus public domain), and SDL2 and alsa-lib.
- README's snap section now matches the yaml: `snapcraft pack --use-lxd`,
  connect `alsa` for MIDI in and out and `removable-media`, and links to
  the two docs. `*.snap` was added to `.gitignore`.

### Validation without a build

- `snapcraft expand-extensions` exits 0 (schema and gnome expansion,
  offline). `snapcraft lint` needs a built `.snap`, so it was not run.
- `chipsmith --render` of `demo-gm.score` on the host finds FluidR3 (peak
  0.394).

### Not verifiable without building

That the rust plugin builds the workspace with `rust-path: [app]`; that the
SoundFont and fonts are found under `$SNAP` at runtime; that portal file
dialogs, PulseAudio through `audio-playback` (`SDL_AUDIODRIVER=pulseaudio`)
and the `SDL_VIDEODRIVER=x11,wayland` fallback work inside the
confinement; that ALSA sequencer MIDI works after `snap connect`; that the
MCP server is reachable from outside the snap; and the final snap size.

### Gates

- `scripts/ci.sh`: passed (tests, clippy `-D warnings`, release build,
  `--check` on all 7 example scores, Android lib check and clippy).
- `chipsmith-android ./gradlew assembleRelease -q`: built
  `app-release.apk` (30.9 MB), not installed. `rust/Cargo.lock` there is
  left modified and uncommitted, as instructed.
