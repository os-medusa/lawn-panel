#!/usr/bin/env bash
# The two exact private source trees remain ignored build inputs, never vendored.
set -euo pipefail
cd "$(dirname "$0")/.."
framework=874c104ccbfc2cdab816f8f2e1f47320b2c952ab
toolkit=05facb22b33c24c1bb4f5f166d25b420b448a989
mkdir -p deps
prepare_one() {
  local repo=$1 sha=$2 path="deps/$1"
  if [[ ! -e "$path" ]]; then
    git clone --no-checkout "https://github.com/os-medusa/$repo.git" "$path"
    git -C "$path" checkout --detach "$sha"
  fi
  [[ "$(git -C "$path" rev-parse HEAD)" == "$sha" ]] || {
    echo "Refusing unexpected dependency revision: $path" >&2; exit 1;
  }
}
prepare_one lawn-toolkit "$toolkit"
prepare_one lawn-framework "$framework"
# Refuse all unexpected changes in the prepared copies. Allow only the exact
# already-prepared manifest rewrite to remain in a previous local build.
git -C deps/lawn-toolkit diff --quiet HEAD --
git -C deps/lawn-framework diff --quiet HEAD -- . ':!Cargo.toml'
python3 - <<'PY'
from pathlib import Path
import subprocess
p=Path("deps/lawn-framework/Cargo.toml")
original=subprocess.check_output(["git","-C","deps/lawn-framework","show","HEAD:Cargo.toml"],text=True)
old='git = "https://github.com/os-medusa/lawn-toolkit", rev = "05facb22b33c24c1bb4f5f166d25b420b448a989"'
assert original.count(old)==1, "Unexpected Framework Toolkit pin"
prepared=original.replace(old,'path = "../lawn-toolkit"')
if p.read_text() not in (original,prepared):
    raise SystemExit("Refusing unrelated Framework Cargo.toml edits")
p.write_text(prepared)
PY

bash scripts/prepare-gpui-native.sh
