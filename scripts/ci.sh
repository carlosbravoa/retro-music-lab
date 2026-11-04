#!/bin/sh
# The CI steps (.github/workflows/ci.yml), runnable locally: tests, clippy,
# the release build, --check on every example score, and the Android check.
#
# No `cargo fmt --check`: the tree is formatted with wide lines that rustfmt's
# defaults would reflow (see docs/plans/usability-wave-1.md, "house style").
set -eu
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$*"; }

step "tests"
cargo test --workspace

step "clippy"
cargo clippy --workspace --all-targets -- -D warnings

step "release build"
cargo build --release

step "example scores"
for f in skills/retromusiclab-score/examples/*.score; do
  out=$(./target/release/retromusiclab "$f" --check) || { echo "$out"; echo "FAILED: $f"; exit 1; }
  echo "$f: $(echo "$out" | tail -n 1)"
done

step "android (lib check, no NDK needed)"
if rustup target list --installed 2>/dev/null | grep -qx aarch64-linux-android; then
  cargo check -p retromusiclab --lib --target aarch64-linux-android
  cargo clippy -p retromusiclab --lib --target aarch64-linux-android -- -D warnings
else
  echo "skipped: rustup target add aarch64-linux-android"
fi

step "ok"
