#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lock="$root/config/dictionaries/warabi-dictionary-core-ea7b1e20291b.json"

python3 - "$root" "$lock" <<'PY'
import hashlib
import json
import sys
import urllib.request
from pathlib import Path

root, lock_path = map(Path, sys.argv[1:])
lock = json.loads(lock_path.read_text())
destination = root / "sources" / "warabi-dictionary-core" / lock["revision"]
destination.mkdir(parents=True, exist_ok=True)
files = [lock["dictionary"]["filename"], *lock["required_notices"]]

for filename in files:
    target = destination / filename
    target.parent.mkdir(parents=True, exist_ok=True)
    if not target.exists():
        partial = target.with_suffix(target.suffix + ".partial")
        url = (
            f"https://huggingface.co/datasets/{lock['repository']}/resolve/"
            f"{lock['revision']}/{filename}"
        )
        urllib.request.urlretrieve(url, partial)
        partial.replace(target)

for filename, expected in lock["notice_sha256"].items():
    digest = hashlib.sha256((destination / filename).read_bytes()).hexdigest()
    if digest != expected:
        raise SystemExit(f"notice hash mismatch for {filename}: {digest}")

dictionary = destination / lock["dictionary"]["filename"]
digest = hashlib.sha256(dictionary.read_bytes()).hexdigest()
if dictionary.stat().st_size != lock["dictionary"]["size_bytes"]:
    raise SystemExit(f"dictionary size mismatch: {dictionary.stat().st_size}")
if digest != lock["dictionary"]["sha256"]:
    raise SystemExit(f"dictionary hash mismatch: {digest}")
print(dictionary)
PY
