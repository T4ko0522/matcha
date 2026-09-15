#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
plan="${1:-$root/config/releases/research-candidate-2026-09-15.json}"
output="${2:-$root/artifacts/phase5/release-manifest.json}"

mkdir -p "$(dirname "$output")"
cargo run --quiet --manifest-path "$root/Cargo.toml" -- build-release-manifest \
  --plan "$plan" \
  --project-root "$root" \
  --output "$output"

printf '%s\n' "$output"
