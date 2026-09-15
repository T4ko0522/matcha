#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 OUTPUT_DIRECTORY" >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
output="$1"
readings="$root/data/learning/mozc-readings-v1.jsonl"
helper="$(command -v mozc_emacs_helper)"
nixpkgs_revision="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["nodes"]["nixpkgs"]["locked"]["rev"])' "$root/flake.lock")"
build_id="google-mozc-2.30.5544.102+nixpkgs-$nixpkgs_revision"

if [ -e "$output" ]; then
  echo "output already exists: $output" >&2
  exit 1
fi

mkdir -p "$output/profile"

python3 "$root/adapters/mozc_learning_benchmark.py" \
  --helper "$helper" \
  --readings "$readings" \
  --output "$output/result.json" \
  --profile "$output/profile" \
  --build-id "$build_id"
