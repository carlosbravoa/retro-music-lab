# Packaging: the snap

`snap/snapcraft.yaml` builds a strictly confined `retro-music-lab` snap (command `retro-music-lab`, binary `bin/retromusiclab` inside) on `core24`
with the `rust` plugin and the `gnome` extension. It bundles the FluidR3 GM
SoundFont and two font families (licenses: `docs/licenses.md`), so General
MIDI and the UI work with nothing else installed.

Store (2026-12-10): 0.2.1 is revision 2 on `latest/stable` and
`latest/edge`, the first stable release. Before it (2026-11-28) the name
`retro-music-lab` was registered and 0.2.0 was
revision 1 on `latest/edge` (`snapcraft upload <file> --release=edge`;
`snapcraft release retro-music-lab 1 stable` promotes it). The LXD build
needed about 6 GB on the disk holding `/var/snap/lxd`; with 5.9 GB free it
filled the disk.

Status (2026-11-06): built with snapcraft 9.2.1 in LXD,
`retro-music-lab_0.1.0_amd64.snap`, 148 MB (the SoundFont is most of it),
`snapcraft lint` clean. Two things broke on the first builds and are fixed
in the yaml:

- **Rust toolchain.** `rust-channel: stable` makes the plugin install the
  rustup snap in the container, but `rustup` is not on the PATH the plugin
  validates with ("'rustup' not found"). A `rust-deps` part now installs
  stable Rust with rustup's script into `$HOME/.cargo`, and the rust part
  uses `rust-channel: none` with `after: [rust-deps]`.
- **Disk.** `source: .` copies the whole working tree into the container,
  `target/` included (15 GB of past builds), which filled the root disk.
  `source-type: git` takes a checkout instead, so commit before packing:
  the snap is built from HEAD, not from the working tree (the yaml itself
  is read from the host).

Audio export (wave Q, 2026-11-26): the MP3 and Ogg Vorbis encoders are C
libraries (LAME; libogg and aoTuV libvorbis) whose crates carry the sources
and compile them with `cc` during `cargo build`, so the rust part's
`build-packages` gained `build-essential` (a C compiler; nothing to link
and no runtime package). FLAC is pure Rust (`flacenc`). Built that way on 2026-11-28
(`retro-music-lab_0.2.0_amd64.snap`, 151 MB, lint clean): the binary from
the unpacked snap renders MP3, Ogg, FLAC and WAV with the bundled
SoundFont. Not yet run under confinement; to check there, see
that `retro-music-lab --render /tmp/x.mp3 song.score` and `.ogg` work
inside it (`snap run --shell`, as below; a confined snap reads `/tmp` as
its own, so pick a path under `$HOME` to look at the result). The Android
build leaves both C encoders out (`cfg(not(target_os = "android"))` in
`app/Cargo.toml`) and writes FLAC and WAV.

## Requirements

- `snapcraft` (9.x tested for expansion) and LXD initialised for your user
  (`lxc list` works without sudo). Multipass works too.
- **About 8 GB free** on the disk holding the LXD storage pool
  (`/var/snap/lxd`): the build container, the gnome-46 SDK snap, a Rust
  toolchain, the release build of the workspace and the 148 MB SoundFont.
  Check with `df -h /var/snap/lxd` first. A full build takes about 35 min;
  a repack after a metadata-only change about a minute while the build
  container exists (`snapcraft clean --use-lxd` removes it).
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
