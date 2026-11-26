#!/usr/bin/env bash
# Locate the Retro Music Lab binary and run it with the given arguments.
# Order: a release build in $RML_REPO, ~/.cargo/bin, PATH, a debug build in
# $RML_REPO, and the snap last (it may be an older build, and its
# confinement cannot read /tmp).
set -euo pipefail

repo="${RML_REPO:-$HOME/extended/devel/retro-music-maker}"
candidates=(
  "$repo/target/release/retromusiclab"
  "$HOME/.cargo/bin/retromusiclab"
  "$(command -v retromusiclab 2>/dev/null || true)"
  "$repo/target/debug/retromusiclab"
  /snap/bin/retro-music-lab
)
for c in "${candidates[@]}"; do
  if [ -n "$c" ] && [ -x "$c" ]; then
    real="$(readlink -f "$c" 2>/dev/null || echo "$c")"
    case "$c $real" in
      */snap/*)
        for a in "$@"; do
          case "$a" in
            /tmp/*|/tmp|*=/tmp/*)
              echo "note: running the snap ($c), which cannot read or write under /tmp ($a);" >&2
              echo "      use a path in your home directory, or build the app (cargo build --release in $repo)." >&2
              break
              ;;
          esac
        done
        ;;
    esac
    exec "$c" "$@"
  fi
done

echo "retromusiclab binary not found. Build it with:" >&2
echo "  cd $repo && cargo build --release -p retromusiclab   (or: cargo install --path app --locked)" >&2
echo "or set RML_REPO to the checkout." >&2
exit 127
