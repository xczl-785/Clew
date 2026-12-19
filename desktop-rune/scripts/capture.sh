#!/usr/bin/env bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/../.." && pwd -P)"
out="${1:-"$repo/.handoff/rune-poc"}"
mkdir -p "$out"
out="$(cd "$out" && pwd -P)"
cd "$repo/desktop-rune"
cargo build --locked
exe="${CARGO_TARGET_DIR:-target}/debug/clew-desktop-rune"
for scene in conversation long review; do
  "$exe" --scene "$scene" --snap "$out/rune-headless-$scene.png" --tree "$out/rune-headless-$scene.tree.txt"
done
