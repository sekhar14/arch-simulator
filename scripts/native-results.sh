#!/usr/bin/env bash
# Writes native results for every example into a folder, for check-wasm.mjs.
#   bash scripts/native-results.sh <folder>
set -euo pipefail
out="$1"
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
for f in "$here"/../examples/*.json; do
  name="$(basename "$f" .json)"
  # Exit code 1 only means the design missed a target.
  bash "$here/engine.sh" cli run "examples/$name.json" --runs 3 --json > "$out/$name.native.json" || [[ $? == 1 ]]
done
