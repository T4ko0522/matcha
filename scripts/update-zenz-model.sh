#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
revision="ddf6e44b2e05ab7ea9a3e31559c5e7948761365c"
filename="ggml-model-Q5_K_M.gguf"
expected_sha256="4de930c06bef8c263aa1aa40684af206db4ce1b96375b3b8ed0ea508e0b14f6c"
destination="$root/models/zenz-v3.1-small/$filename"
url="https://huggingface.co/Miwa-Keita/zenz-v3.1-small-gguf/resolve/$revision/$filename"

mkdir -p "$(dirname "$destination")"
temporary="$destination.partial"
curl --fail --location --retry 3 --output "$temporary" "$url"
actual_sha256="$(sha256sum "$temporary" | cut -d ' ' -f 1)"
if [ "$actual_sha256" != "$expected_sha256" ]; then
  echo "model hash mismatch: expected $expected_sha256, got $actual_sha256" >&2
  exit 1
fi
mv "$temporary" "$destination"
printf '%s\n' "$destination"
