#!/usr/bin/env bash
# The dependency trees remain ignored build inputs, never vendored.
set -euo pipefail
cd "$(dirname "$0")/.."
framework_ref=refs/heads/main
framework_url=https://github.com/os-medusa/lawn-framework.git
framework=${LAWN_PANEL_FRAMEWORK_REV:-}
if [[ -z "$framework" ]]; then
  framework=$(git ls-remote --exit-code "$framework_url" "$framework_ref" | cut -f1)
fi
[[ "$framework" =~ ^[0-9a-f]{40}$ ]] || {
  echo "Framework revision must be a full Git SHA" >&2; exit 1;
}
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
# The helper permits only the exact generated sibling Toolkit manifest.
python3 scripts/prepare-framework.py "$framework"
git -C deps/lawn-toolkit diff --quiet HEAD --

bash scripts/prepare-gpui-native.sh
