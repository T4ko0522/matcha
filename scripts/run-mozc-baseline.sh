#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 OUTPUT_DIRECTORY" >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
output="$1"
dataset="$root/data/benchmarks/ajimee-jwtd-v2-v1/dataset.jsonl"
helper="$(command -v mozc_emacs_helper)"
nixpkgs_revision="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["nodes"]["nixpkgs"]["locked"]["rev"])' "$root/flake.lock")"
build_id="google-mozc-2.30.5544.102+nixpkgs-$nixpkgs_revision"

if [ -e "$output" ]; then
  echo "output already exists: $output" >&2
  exit 1
fi

mkdir -p "$output/profile/.config/mozc"
python3 - "$output/profile/.config/mozc/config1.db" <<'PY'
import sys
from pathlib import Path

# Mozc Config protobuf: incognito_mode=true, history_learning_level=NO_HISTORY.
Path(sys.argv[1]).write_bytes(bytes.fromhex("a00101900302"))
PY

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- run-adapter \
  --dataset "$dataset" \
  --output-dir "$output/run" \
  --adapter "$root/adapters/mozc_emacs_adapter.py" \
  --adapter-arg=--helper \
  --adapter-arg="$helper" \
  --adapter-arg=--profile \
  --adapter-arg="$output/profile" \
  --adapter-arg=--build-id \
  --adapter-arg="$build_id" \
  --candidate-limit 1 \
  --deadline-ms 1000 \
  --warmup-reading にほんごにゅうりょく

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- evaluate \
  --dataset "$dataset" \
  --responses "$output/run/responses.jsonl" \
  --output-dir "$output/evaluation" \
  --engine-id mozc-emacs-helper \
  --engine-build-id "$build_id" \
  --candidate-limit 1
