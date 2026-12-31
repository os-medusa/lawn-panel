#!/usr/bin/env bash
# The dependency trees remain ignored build inputs, never vendored.
set -euo pipefail
cd "$(dirname "$0")/.."
framework=c1768ac16334df87ec2178bd0c3f8111151603a0
toolkit_url=https://github.com/os-medusa/lawn-toolkit.git
toolkit_ref=refs/heads/main
# Resolve main exactly once. Release/CI callers may provide the recorded SHA
# for a reproducible build even if main advances in the meantime.
toolkit=${LAWN_PANEL_TOOLKIT_REV:-}
if [[ -z "$toolkit" ]]; then
  toolkit=$(git ls-remote --exit-code "$toolkit_url" "$toolkit_ref" | cut -f1)
fi
[[ "$toolkit" =~ ^[0-9a-f]{40}$ ]] || {
  echo "Invalid Toolkit revision (expected a full Git SHA)" >&2; exit 1;
}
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
# Toolkit follows main for normal builds, including an existing clean,
# detached prepared checkout. Never discard user edits or a local branch.
path=deps/lawn-toolkit
if [[ -L "$path" ]]; then
  echo "Refusing symlink at $path" >&2; exit 1
elif [[ ! -e "$path" ]]; then
  git clone --no-checkout "$toolkit_url" "$path"
  git -C "$path" checkout --detach "$toolkit"
else
  [[ "$(git -C "$path" rev-parse --show-toplevel)" == "$(cd "$path" && pwd -P)" ]]
  [[ -z "$(git -C "$path" status --porcelain=v1 --untracked-files=all)" ]] || {
    echo "Refusing changes in $path" >&2; exit 1;
  }
  if [[ "$(git -C "$path" rev-parse HEAD)" != "$toolkit" ]]; then
    if git -C "$path" symbolic-ref --quiet HEAD >/dev/null; then
      echo "Refusing to replace local branch in $path" >&2; exit 1
    fi
    git -C "$path" fetch --no-tags "$toolkit_url" "$toolkit"
    git -C "$path" checkout --detach "$toolkit"
  fi
fi
[[ "$(git -C "$path" rev-parse HEAD)" == "$toolkit" ]]
printf 'Panel Toolkit revision: %s\n' "$toolkit"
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
old='git = "https://github.com/os-medusa/lawn-toolkit", rev = "edbce85d17a9bae34b53ed2b3a364877daac7b46"'
assert original.count(old)==1, "Unexpected Framework Toolkit pin"
prepared=original.replace(old,'path = "../lawn-toolkit"')
if p.read_text() not in (original,prepared):
    raise SystemExit("Refusing unrelated Framework Cargo.toml edits")
p.write_text(prepared)
PY

bash scripts/prepare-gpui-native.sh
