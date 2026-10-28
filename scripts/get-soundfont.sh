#!/bin/sh
# Put a General MIDI SoundFont where Chipsmith finds it (assets/*.sf2).
# Prefers the system FluidR3 (MIT licensed, package fluid-soundfont-gm).
set -e
cd "$(dirname "$0")/.."
mkdir -p assets
for f in /usr/share/sounds/sf2/FluidR3_GM.sf2 /usr/share/soundfonts/FluidR3_GM.sf2 /usr/share/sounds/sf2/default-GM.sf2 /usr/share/sounds/sf2/TimGM6mb.sf2; do
  if [ -f "$f" ]; then
    ln -sf "$f" assets/$(basename "$f")
    echo "linked $f -> assets/"
    exit 0
  fi
done
echo "No system SoundFont found. Install one, e.g.:"
echo "  sudo apt install fluid-soundfont-gm      # Debian/Ubuntu (MIT licensed FluidR3)"
echo "  sudo dnf install fluid-soundfont-gm      # Fedora"
echo "or set CHIPSMITH_SF2=/path/to/file.sf2"
exit 1
