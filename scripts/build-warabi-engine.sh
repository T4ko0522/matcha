#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
revision="0219bedcfb0792ec1e5ef4a52e544f7340926a5f"
archive_sha256="60c7f0b7afb4bafed5a762ef42c81ff34af06b3e99e466361305026809a3fbaa"
source_root="$root/sources/warabi-engine"
archive="$source_root/warabi-engine-$revision.tar.gz"
source="$source_root/$revision"
target="$root/target/warabi-engine-$revision"
patch_file="$root/patches/warabi-engine-linux-ort-features.patch"

mkdir -p "$source_root"
if [ ! -f "$archive" ]; then
  curl --fail --location --retry 3 --output "$archive.partial" \
    "https://github.com/fa0311/warabi-engine/archive/$revision.tar.gz"
  mv "$archive.partial" "$archive"
fi
echo "$archive_sha256  $archive" | sha256sum --check --status

if [ ! -d "$source" ]; then
  temporary="$source.partial-$$"
  mkdir -p "$temporary"
  tar -xzf "$archive" --strip-components=1 -C "$temporary"
  mv "$temporary" "$source"
fi

if grep -q '"tls-native", "directml"' "$source/crates/ime-reranker/Cargo.toml"; then
  patch --directory "$source" --strip 1 < "$patch_file" >/dev/null
fi
grep -q 'features = \["std", "download-binaries", "tls-native"\]' \
  "$source/crates/ime-reranker/Cargo.toml"

CARGO_TARGET_DIR="$target" cargo build \
  --manifest-path "$source/Cargo.toml" \
  --release \
  --locked \
  --package ime-ffi \
  --features c-api,reranker

library="$target/release/libime_ffi.so"
test -f "$library"
printf '%s\n' "$library"
