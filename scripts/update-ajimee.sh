#!/usr/bin/env bash
set -euo pipefail

repository="https://github.com/azooKey/AJIMEE-Bench"
revision="401666cd56d1a570c2021798b64b6da4396bfd45"
source_path="JWTD_v2/v1/evaluation_items.json"
source_sha256="e9eb668fd6aa14b1e26436f429b5550108af0a1dfd443b8cea0bcb3ab3028fca"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
temporary="$(mktemp -d)"
trap 'rm -r -- "$temporary"' EXIT

curl --fail --location --silent --show-error \
  "$repository/raw/$revision/$source_path" \
  --output "$temporary/evaluation_items.json"

cargo run --quiet --manifest-path "$root/Cargo.toml" -- import-ajimee \
  --input "$temporary/evaluation_items.json" \
  --output-dir "$temporary/imported" \
  --repository "$repository" \
  --revision "$revision" \
  --expected-sha256 "$source_sha256"

destination="$root/data/benchmarks/ajimee-jwtd-v2-v1"
mkdir -p "$destination"
install -m 0644 "$temporary/imported/dataset.jsonl" "$destination/dataset.jsonl"
install -m 0644 "$temporary/imported/provenance.jsonl" "$destination/provenance.jsonl"
install -m 0644 "$temporary/imported/source.json" "$destination/source.json"
