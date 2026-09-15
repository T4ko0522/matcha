#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ] || [[ ! "$1" =~ ^(B0|B1|BX0|BX1)$ ]]; then
  echo "usage: $0 B0|B1|BX0|BX1 OUTPUT_DIRECTORY" >&2
  exit 2
fi

experiment="$1"
output="$2"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dataset="$root/data/benchmarks/ajimee-jwtd-v2-v1/dataset.jsonl"
image="matcha/hazkey-b0:23c78b1"

if [[ "$experiment" == BX* ]]; then
  model="$root/models/zenz-v3.1-xsmall/ggml-model-Q5_K_M.gguf"
  model_sha256="189638370c43292fd54ba5e83854b24887ddd57e8914e19095514e663f60c7f5"
  update_model="$root/scripts/update-zenz-xsmall-model.sh"
else
  model="$root/models/zenz-v3.1-small/ggml-model-Q5_K_M.gguf"
  model_sha256="4de930c06bef8c263aa1aa40684af206db4ce1b96375b3b8ed0ea508e0b14f6c"
  update_model="$root/scripts/update-zenz-model.sh"
fi

if [ -e "$output" ]; then
  echo "output already exists: $output" >&2
  exit 1
fi
if [ ! -f "$model" ]; then
  "$update_model"
fi
echo "$model_sha256  $model" | sha256sum --check --status

if ! docker image inspect "$image" >/dev/null 2>&1; then
  docker build --progress=plain \
    --build-arg ENABLE_ZENZAI=ON \
    --file "$root/containers/hazkey-a0/Dockerfile" \
    --tag "$image" \
    "$root"
fi

mkdir -p "$output"
docker image inspect "$image" > "$output/image-inspect.json"
image_id="$(docker image inspect "$image" --format '{{.Id}}')"
build_id="hazkey-23c78b1a35f828288061145c6dfc73dc53916667-${experiment,,}+$image_id+model-$model_sha256"

adapter_arguments=(
  --adapter-arg run
  --adapter-arg=--rm
  --adapter-arg=-i
  --adapter-arg=--volume
  --adapter-arg="$model:/model/zenzai.gguf:ro"
  --adapter-arg "$image"
  --adapter-arg=--zenzai
  --adapter-arg=--model
  --adapter-arg=/model/zenzai.gguf
  --adapter-arg=--build-id
  --adapter-arg="$build_id"
)
context_arguments=()
if [[ "$experiment" == *1 ]]; then
  adapter_arguments+=(--adapter-arg=--use-context)
  context_arguments+=(--use-context)
fi

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- run-adapter \
  --dataset "$dataset" \
  --output-dir "$output/run" \
  --adapter docker \
  "${adapter_arguments[@]}" \
  "${context_arguments[@]}" \
  --candidate-limit 5 \
  --deadline-ms 2000 \
  --warmup-reading にほんごにゅうりょく

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- evaluate \
  --dataset "$dataset" \
  --responses "$output/run/responses.jsonl" \
  --output-dir "$output/evaluation" \
  --engine-id hazkey \
  --engine-build-id "$build_id" \
  --candidate-limit 5
