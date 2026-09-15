#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lock="$root/config/dictionaries/mozc-2.30.5544.102.json"
revision="225996e67fa694a005a108a425a4186f618784a8"
source_root="$root/sources/mozc"
archive="$source_root/google-mozc-$revision.tar.gz"
destination="$source_root/$revision"
url="https://github.com/google/mozc/archive/$revision.tar.gz"

mkdir -p "$source_root"
if [ ! -f "$archive" ]; then
  curl --fail --location --retry 3 --output "$archive.partial" "$url"
  mv "$archive.partial" "$archive"
fi

python3 - "$lock" "$archive" "$destination" <<'PY'
import hashlib
import json
import shutil
import sys
import tarfile
from pathlib import Path

lock_path, archive_path, destination_path = map(Path, sys.argv[1:])
lock = json.loads(lock_path.read_text())

def digest(path: Path) -> str:
    value = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()

actual_archive = digest(archive_path)
if actual_archive != lock["archive_sha256"]:
    raise SystemExit(f"archive hash mismatch: {actual_archive}")

temporary = destination_path.with_name(destination_path.name + ".partial")
if temporary.exists():
    shutil.rmtree(temporary)
if not destination_path.exists():
    temporary.mkdir()
    prefix = f"mozc-{lock['revision']}/"
    members = {
        "LICENSE": prefix + "LICENSE",
        **{
            name: prefix + "src/data/dictionary_oss/" + name
            for name in lock["files"]
            if name != "LICENSE"
        },
    }
    with tarfile.open(archive_path, "r:gz") as archive:
        for output_name, member_name in members.items():
            source = archive.extractfile(member_name)
            if source is None:
                raise SystemExit(f"missing archive member: {member_name}")
            (temporary / output_name).write_bytes(source.read())
    temporary.rename(destination_path)

for name, expected in lock["files"].items():
    actual = digest(destination_path / name)
    if actual != expected:
        raise SystemExit(f"file hash mismatch for {name}: {actual}")
print(destination_path)
PY
