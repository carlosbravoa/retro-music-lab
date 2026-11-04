#!/usr/bin/env bash
# Locate the Retro Music Lab binary and run it with the given arguments.
# Order: PATH, snap, ~/.cargo/bin, then a build in $RML_REPO.
set -euo pipefail

repo="${RML_REPO:-$HOME/extended/devel/retro-music-maker}"
candidates=(
  "$(command -v retromusiclab 2>/dev/null || true)"
  /snap/bin/retro-music-lab
  "$HOME/.cargo/bin/retromusiclab"
  "$repo/target/release/retromusiclab"
  "$repo/target/debug/retromusiclab"
)
for c in "${candidates[@]}"; do
  if [ -n "$c" ] && [ -x "$c" ]; then
    exec "$c" "$@"
  fi
done

echo "retromusiclab binary not found. Build it with:" >&2
echo "  cd $repo && cargo install --path app --locked" >&2
echo "or set RML_REPO to the checkout." >&2
exit 127
