#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ] || [[ ! "$1" =~ ^(HL0|HL1|HM0|HM1)$ ]]; then
  echo "usage: $0 HL0|HL1|HM0|HM1 OUTPUT_DIRECTORY" >&2
  exit 2
fi

experiment="$1"
output="$2"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dataset="$root/data/benchmarks/ajimee-jwtd-v2-v1/dataset.jsonl"
responses="$root/artifacts/phase1-v2/a0/run/responses.jsonl"

if [ -e "$output" ]; then
  echo "output already exists: $output" >&2
  exit 1
fi
if [[ "$experiment" == HL* ]]; then tier=lite; else tier=max; fi
"$root/scripts/update-warabi-reranker.sh" "$tier" >/dev/null
scorer="$("$root/scripts/build-warabi-reranker-cli.sh")"
scorer_hash="$(sha256sum "$scorer" | cut -d' ' -f1)"
patch_hash="$(sha256sum "$root/patches/warabi-engine-linux-ort-features.patch" | cut -d' ' -f1)"
read -r model_revision model_hash < <(python3 - "$root/config/models/warabi-reranker-v2-$tier.json" <<'PY'
import json, sys
lock = json.load(open(sys.argv[1]))
print(lock["revision"], lock["required_files"]["model.onnx"]["sha256"])
PY
)
model="$root/models/warabi-reranker-v2-$tier/$model_revision"
build_id="hazkey-a0-trace+warabi-$tier-$model_hash+scorer-$scorer_hash+patch-$patch_hash"
adapter_arguments=(
  --adapter-arg=--scorer --adapter-arg="$scorer"
  --adapter-arg=--model --adapter-arg="$model"
  --adapter-arg=--responses --adapter-arg="$responses"
  --adapter-arg=--build-id --adapter-arg="$build_id"
)
context_arguments=()
if [[ "$experiment" == *1 ]]; then
  adapter_arguments+=(--adapter-arg=--use-context)
  context_arguments+=(--use-context)
fi

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- run-adapter \
  --dataset "$dataset" \
  --output-dir "$output/run" \
  --adapter "$root/adapters/warabi_trace_rerank_adapter.py" \
  "${adapter_arguments[@]}" \
  "${context_arguments[@]}" \
  --candidate-limit 5 \
  --deadline-ms 2000

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- evaluate \
  --dataset "$dataset" \
  --responses "$output/run/responses.jsonl" \
  --output-dir "$output/evaluation" \
  --engine-id hazkey-warabi-trace \
  --engine-build-id "$build_id" \
  --candidate-limit 5

"$root/scripts/combine_trace_latency.py" \
  --base "$responses" \
  --reranker "$output/run/responses.jsonl" \
  --output "$output/combined-latency.json"
