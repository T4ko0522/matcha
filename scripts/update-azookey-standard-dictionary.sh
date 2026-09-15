#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lock="$root/config/dictionaries/azookey-standard-e9796e052793.json"
revision="e9796e052793c0d4ac304a27f9db4b7beb7cd43c"
source_root="$root/sources/azookey-standard"
archive="$source_root/azookey-standard-$revision.tar.gz"
destination="$source_root/$revision"
url="https://github.com/azooKey/azooKey_dictionary_storage/archive/$revision.tar.gz"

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

def dictionary_tree_digest(root: Path) -> tuple[str, int]:
    value = hashlib.sha256()
    paths = sorted(path for path in root.rglob("*") if path.is_file())
    for path in paths:
        relative = path.relative_to(root).as_posix()
        value.update(f"{digest(path)}  {relative}\n".encode())
    return value.hexdigest(), len(paths)

actual_archive = digest(archive_path)
if actual_archive != lock["archive_sha256"]:
    raise SystemExit(f"archive hash mismatch: {actual_archive}")

temporary = destination_path.with_name(destination_path.name + ".partial")
if temporary.exists():
    shutil.rmtree(temporary)
if not destination_path.exists():
    prefix = f"azooKey_dictionary_storage-{lock['revision']}/"
    temporary.mkdir()
    with tarfile.open(archive_path, "r:gz") as archive:
        for member in archive.getmembers():
            if member.name in {prefix + "LICENSE", prefix + "README.md"} or member.name.startswith(prefix + "Dictionary/"):
                relative = Path(member.name).relative_to(prefix)
                if member.isdir():
                    (temporary / relative).mkdir(parents=True, exist_ok=True)
                    continue
                source = archive.extractfile(member)
                if source is None:
                    raise SystemExit(f"missing archive member body: {member.name}")
                target = temporary / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(source.read())
    temporary.rename(destination_path)

for name, expected in lock["files"].items():
    actual = digest(destination_path / name)
    if actual != expected:
        raise SystemExit(f"file hash mismatch for {name}: {actual}")

tree_hash, file_count = dictionary_tree_digest(destination_path / "Dictionary")
if tree_hash != lock["dictionary_tree_sha256"]:
    raise SystemExit(f"dictionary tree hash mismatch: {tree_hash}")
if file_count != lock["dictionary_file_count"]:
    raise SystemExit(f"dictionary file count mismatch: {file_count}")
print(destination_path)
PY
