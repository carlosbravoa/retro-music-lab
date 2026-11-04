#!/usr/bin/env bash
# Copy the retromusiclab-score skill (with fresh docs and demo scores) to
# ~/.claude/skills so any Claude Code session can compose for Retro Music Lab.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
src="$here/skills/retromusiclab-score"
dst="${1:-$HOME/.claude/skills/retromusiclab-score}"

# keep the format and MCP references identical to the repo docs
cp "$here/docs/score-format-v2.md" "$src/score-format-v2.md"
cp "$here/docs/mcp-tools.md" "$src/mcp.md"

# regenerate the demo scores if a binary is available
bin="$src/scripts/retromusiclab.sh"
if "$bin" --help >/dev/null 2>&1; then
  mkdir -p "$src/examples"
  for chip in nes gameboy c64 atari gm; do
    "$bin" --demo "$chip" --save "$src/examples/demo-$chip.score" >/dev/null
  done
fi

mkdir -p "$dst"
rm -rf "$dst"/*
cp -r "$src"/. "$dst"/
chmod +x "$dst/scripts/retromusiclab.sh"
echo "installed to $dst"
