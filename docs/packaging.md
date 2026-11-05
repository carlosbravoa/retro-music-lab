# Packaging: the snap

`snap/snapcraft.yaml` builds a strictly confined `retro-music-lab` snap (command `retro-music-lab`, binary `bin/retromusiclab` inside) on `core24`
with the `rust` plugin and the `gnome` extension. It bundles the FluidR3 GM
SoundFont and two font families (licenses: `docs/licenses.md`), so General
MIDI and the UI work with nothing else installed.

Status (2026-11-02): the yaml passes `snapcraft expand-extensions` (schema
and extension expansion, offline); the snap has not been built yet because
the disk had 7.6 GB free.

## Requirements

- `snapcraft` (9.x tested for expansion) and LXD initialised for your user
  (`lxc list` works without sudo). Multipass works too.
- **About 15 GB free** on the disk holding the LXD storage pool and the
  project: the build container, the gnome-46 SDK snap, a Rust toolchain, the
  release build of the workspace and the 148 MB SoundFont. Check with
  `df -h . /var/snap/lxd` first.
- Network access during the build (rustup, crates.io, Ubuntu archive).

## Build

```sh
cd ~/extended/devel/retro-music-maker
snapcraft pack --use-lxd          # older snapcraft: plain `snapcraft`
# result: retro-music-lab_<version>_amd64.snap in the project root (*.snap is git-ignored)
snapcraft clean --use-lxd         # removes the build container afterwards
```

The version comes from `version = ` in the workspace `Cargo.toml`.
Do not use `--destructive-mode` on a desktop machine: it installs the build
packages on the host.

## Install and connect

```sh
sudo snap install --dangerous ./retro-music-lab_*_amd64.snap
sudo snap connect retro-music-lab:alsa             # hardware MIDI in and out (ALSA sequencer)
sudo snap connect retro-music-lab:removable-media  # songs on USB drives under /media
```

`audio-playback`, `home`, `network`, `network-bind` and the desktop plugs
from the gnome extension (`desktop`, `wayland`, `x11`, `opengl`, file
dialogs through the xdg-desktop-portal) connect automatically. `alsa` and
`removable-media` are manual. The MCP server binds only `127.0.0.1`, which
`network-bind` covers.

Inside the snap, settings, the library and the autosave folder live under
`~/snap/retro-music-lab/current/.config/retromusiclab/` (the app follows
`$XDG_CONFIG_HOME`, which snapd points into `$SNAP_USER_DATA`).

## Test the SoundFont lookup inside the snap

```sh
snap run --shell retro-music-lab
# now inside the confinement:
echo "$SNAP"; ls -l "$SNAP/usr/share/sounds/sf2/"
ls "$SNAP/usr/share/doc/fluid-soundfont-gm/copyright"
SDL_AUDIODRIVER=dummy "$SNAP/bin/retromusiclab" --render /tmp/gm.wav "$HOME/song.score"
# song.score: any song with a GM track, e.g. a copy of skills/retromusiclab-score/examples/demo-gm.score
exit
```

`crates/sf2::candidate_paths` tries, first match wins: `$RML_SF2`,
`assets/*.sf2` relative to the working directory, then
`$SNAP/usr/share/sounds/sf2/FluidR3_GM.sf2`, then the system paths. A
render that prints a non-zero peak for a GM track proves the bundled file was
found; `--render` exits with "no SoundFont found (set RML_SF2)" if not.
To use another SoundFont in the snap, put it under `$HOME` and run
`RML_SF2=$HOME/MyFont.sf2 retro-music-lab`.

## What to check on the first real build

- The GM track sounds (above) and the UI font is Ubuntu, not egui's default.
- Open and Save dialogs appear (portal) and can reach `$HOME`.
- A USB MIDI keyboard shows up after `snap connect retro-music-lab:alsa`.
- The MCP server (port from the app's MCP panel or `RML_MCP_PORT`) answers on localhost from outside the snap.
- `snapcraft lint` passes once a `.snap` exists (it needs the built file).
