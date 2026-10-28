#!/usr/bin/env bash
# Locate the Chipsmith binary and run it with the given arguments.
# Order: PATH, snap, ~/.cargo/bin, then a build in $CHIPSMITH_REPO.
set -euo pipefail

repo="${CHIPSMITH_REPO:-$HOME/extended/devel/retro-music-maker}"
candidates=(
  "$(command -v chipsmith 2>/dev/null || true)"
  /snap/bin/chipsmith
  "$HOME/.cargo/bin/chipsmith"
  "$repo/target/release/chipsmith"
  "$repo/target/debug/chipsmith"
)
for c in "${candidates[@]}"; do
  if [ -n "$c" ] && [ -x "$c" ]; then
    exec "$c" "$@"
  fi
done

echo "chipsmith binary not found. Build it with:" >&2
echo "  cd $repo && cargo install --path app --locked" >&2
echo "or set CHIPSMITH_REPO to the checkout." >&2
exit 127
