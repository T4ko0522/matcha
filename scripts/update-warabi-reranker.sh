#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ] || [[ ! "$1" =~ ^(lite|max)$ ]]; then
  echo "usage: $0 lite|max" >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tier="$1"
lock="$root/config/models/warabi-reranker-v2-$tier.json"

python3 - "$root" "$lock" <<'PY'
import hashlib
import json
import sys
import urllib.request
from pathlib import Path

root, lock_path = map(Path, sys.argv[1:])
lock = json.loads(lock_path.read_text())
destination = root / "models" / f"warabi-reranker-v2-{lock['tier']}" / lock["revision"]
destination.mkdir(parents=True, exist_ok=True)

for filename, expected in lock["required_files"].items():
    target = destination / filename
    if not target.exists():
        partial = target.with_suffix(target.suffix + ".partial")
        url = (
            f"https://huggingface.co/{lock['repository']}/resolve/"
            f"{lock['revision']}/{filename}"
        )
        urllib.request.urlretrieve(url, partial)
        partial.replace(target)
    digest = hashlib.sha256(target.read_bytes()).hexdigest()
    if target.stat().st_size != expected["size_bytes"]:
        raise SystemExit(f"size mismatch for {filename}: {target.stat().st_size}")
    if digest != expected["sha256"]:
        raise SystemExit(f"hash mismatch for {filename}: {digest}")

print(destination)
PY
