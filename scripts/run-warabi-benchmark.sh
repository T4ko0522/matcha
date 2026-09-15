#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ] || [[ ! "$1" =~ ^(W0|WL0|WL1|WM0|WM1)$ ]]; then
  echo "usage: $0 W0|WL0|WL1|WM0|WM1 OUTPUT_DIRECTORY" >&2
  exit 2
fi

experiment="$1"
output="$2"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dataset="$root/data/benchmarks/ajimee-jwtd-v2-v1/dataset.jsonl"
engine_revision="0219bedcfb0792ec1e5ef4a52e544f7340926a5f"
dictionary_revision="ea7b1e20291bf119a1e70bdd588fcf1e1d2ab880"
dictionary_sha256="affd82179c324934801b1bcbf64b0c503f81b754762bc714f0bc51f3c5139cd4"
dictionary="$root/sources/warabi-dictionary-core/$dictionary_revision/dictionary.sqlite3"

if [ -e "$output" ]; then
  echo "output already exists: $output" >&2
  exit 1
fi

"$root/scripts/update-warabi-dictionary-core.sh" >/dev/null
library="$("$root/scripts/build-warabi-engine.sh")"
library_hash="$(sha256sum "$library" | cut -d' ' -f1)"
patch_hash="$(sha256sum "$root/patches/warabi-engine-linux-ort-features.patch" | cut -d' ' -f1)"

adapter_arguments=(
  --adapter-arg=--library
  --adapter-arg="$library"
  --adapter-arg=--dictionary
  --adapter-arg="$dictionary"
)
context_arguments=()
model_hash="none"
if [[ "$experiment" == WL* ]]; then
  tier=lite
elif [[ "$experiment" == WM* ]]; then
  tier=max
else
  tier=none
fi
if [ "$tier" != none ]; then
  "$root/scripts/update-warabi-reranker.sh" "$tier" >/dev/null
  model_lock="$root/config/models/warabi-reranker-v2-$tier.json"
  read -r model_revision model_hash < <(python3 - "$model_lock" <<'PY'
import json, sys
lock = json.load(open(sys.argv[1]))
print(lock["revision"], lock["required_files"]["model.onnx"]["sha256"])
PY
)
  model="$root/models/warabi-reranker-v2-$tier/$model_revision"
  adapter_arguments+=(--adapter-arg=--model --adapter-arg="$model")
fi
if [[ "$experiment" == *1 ]]; then
  context_arguments+=(--use-context)
fi

build_id="warabi-$engine_revision+lib-$library_hash+patch-$patch_hash+dict-$dictionary_sha256+model-$model_hash+cpu"
cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- run-adapter \
  --dataset "$dataset" \
  --output-dir "$output/run" \
  --adapter "$root/adapters/warabi_c_api_adapter.py" \
  "${adapter_arguments[@]}" \
  --adapter-arg=--build-id \
  --adapter-arg="$build_id" \
  "${context_arguments[@]}" \
  --candidate-limit 5 \
  --deadline-ms 2000 \
  --warmup-reading にほんごにゅうりょく

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- evaluate \
  --dataset "$dataset" \
  --responses "$output/run/responses.jsonl" \
  --output-dir "$output/evaluation" \
  --engine-id warabi-engine \
  --engine-build-id "$build_id" \
  --candidate-limit 5
