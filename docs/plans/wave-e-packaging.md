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
