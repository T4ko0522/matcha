#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
"$root/scripts/build-warabi-engine.sh" >/dev/null
cargo build \
  --manifest-path "$root/tools/warabi-reranker-cli/Cargo.toml" \
  --release \
  --locked
printf '%s\n' "$root/tools/warabi-reranker-cli/target/release/warabi-reranker-cli"
