#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 OUTPUT_DIRECTORY" >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
output="$1"
mozc_revision="225996e67fa694a005a108a425a4186f618784a8"
azookey_revision="e9796e052793c0d4ac304a27f9db4b7beb7cd43c"
staging="$output.partial.$$"

if [ -e "$output" ] || [ -e "$staging" ]; then
  echo "output or staging directory already exists: $output" >&2
  exit 1
fi

cleanup() {
  python3 - "$staging" <<'PY'
import shutil
import sys
from pathlib import Path

path = Path(sys.argv[1])
if path.exists():
    shutil.rmtree(path)
PY
}
trap cleanup EXIT

"$root/scripts/update-mozc-dictionary-source.sh"
"$root/scripts/update-azookey-standard-dictionary.sh"
mkdir -p "$staging"

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- \
  import-mozc-dictionary \
  --input-dir "$root/sources/mozc/$mozc_revision" \
  --output-dir "$staging/mozc-normalized" \
  --source-revision "$mozc_revision" \
  --expected-id-def-sha256 93969838baa0b8eee49ba17046ec24467cf51f864abf7283f75a024eac8fea47

cargo run --quiet --release --manifest-path "$root/Cargo.toml" -- \
  import-azoo-key-dictionary \
  --input-dir "$root/sources/azookey-standard/$azookey_revision/Dictionary" \
  --output-dir "$staging/azookey-standard"

python3 - "$root" "$staging" <<'PY'
import hashlib
import json
import sys
from pathlib import Path

root, staging = map(Path, sys.argv[1:])

def digest(path: Path) -> str:
    value = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()

files = {
    "mozc_source_lock": root / "config/dictionaries/mozc-2.30.5544.102.json",
    "azookey_source_lock": root / "config/dictionaries/azookey-standard-e9796e052793.json",
    "mozc_import": staging / "mozc-normalized/manifest.json",
    "azookey_import": staging / "azookey-standard/manifest.json",
}
manifest = {
    "schema_version": 1,
    "artifacts": {
        name: {"path": str(path.relative_to(root if name.endswith("lock") else staging)), "sha256": digest(path)}
        for name, path in files.items()
    },
}
(staging / "manifest.json").write_text(
    json.dumps(manifest, ensure_ascii=False, indent=2) + "\n"
)
PY

mv "$staging" "$output"
trap - EXIT
