#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 OUTPUT_DIRECTORY" >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
output="$1"
dataset="$root/data/benchmarks/ajimee-jwtd-v2-v1/dataset.jsonl"
image="matcha/hazkey-a0:23c78b1"
build_id="hazkey-23c78b1a35f828288061145c6dfc73dc53916667-a0"

if [ -e "$output" ]; then
  echo "output already exists: $output" >&2
  exit 1
fi

docker build --progress=plain \
  --file "$root/containers/hazkey-a0/Dockerfile" \
  --tag "$image" \
  "$root"

mkdir -p "$output"
docker image inspect "$image" > "$output/image-inspect.json"
image_id="$(docker image inspect "$image" --format '{{.Id}}')"
build_id="$build_id+$image_id"

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- run-adapter \
  --dataset "$dataset" \
  --output-dir "$output/run" \
  --adapter docker \
  --adapter-arg run \
  --adapter-arg=--rm \
  --adapter-arg=-i \
  --adapter-arg "$image" \
  --adapter-arg=--build-id \
  --adapter-arg "$build_id" \
  --candidate-limit 5 \
  --deadline-ms 1000 \
  --warmup-reading にほんごにゅうりょく

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- evaluate \
  --dataset "$dataset" \
  --responses "$output/run/responses.jsonl" \
  --output-dir "$output/evaluation" \
  --engine-id hazkey \
  --engine-build-id "$build_id" \
  --candidate-limit 5
