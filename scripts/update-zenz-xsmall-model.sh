#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
revision="5c0c4db8c8cc66a6ef01520475bebd56b41f6236"
filename="ggml-model-Q5_K_M.gguf"
expected_sha256="189638370c43292fd54ba5e83854b24887ddd57e8914e19095514e663f60c7f5"
destination="$root/models/zenz-v3.1-xsmall/$filename"
url="https://huggingface.co/Miwa-Keita/zenz-v3.1-xsmall-gguf/resolve/$revision/$filename"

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
