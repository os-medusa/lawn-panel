#!/usr/bin/env bash
# Isolated source-level integration, not a desktop installation or GPU/KMS qualification.
set -euo pipefail
: "${PANEL_SOURCE:?}" "${COMPOSITOR_SOURCE:?}" "${LAWN_TOOLKIT_CHECKOUT:?}" "${EVIDENCE_DIR:?}"
: "${LAWN_COMPOSITOR_REV:?}" "${LAWN_COMPOSITOR_TOOLKIT_REV:?}"
fixture="$PANEL_SOURCE/ci/native-e2e"
mkdir -p "$EVIDENCE_DIR"
[[ "$(git -C "$COMPOSITOR_SOURCE" rev-parse HEAD)" == "$LAWN_COMPOSITOR_REV" ]]
[[ "$(git -C "$LAWN_TOOLKIT_CHECKOUT" rev-parse HEAD)" == "$LAWN_COMPOSITOR_TOOLKIT_REV" ]]
git -C "$COMPOSITOR_SOURCE" diff --quiet HEAD --
(
  cd "$fixture"
  sha256sum --check patches.sha256
)
# These are deliberately local compatibility + fixture patches applied only
# to the exact pinned disposable compositor checkout. No upstream write.
while IFS= read -r patch; do
  [[ "$patch" =~ ^[[:alnum:]_.-]+\.patch$ ]]
  git -C "$COMPOSITOR_SOURCE" apply --check "$fixture/$patch"
  git -C "$COMPOSITOR_SOURCE" apply "$fixture/$patch"
done < "$fixture/patches.txt"
git -C "$COMPOSITOR_SOURCE" diff --exit-code HEAD -- Cargo.lock Cargo.toml
(
  cd "$PANEL_SOURCE"
  bash scripts/prepare-deps.sh
  cargo build --locked --bin lawn-panel
) 2>&1 | tee "$EVIDENCE_DIR/panel-build.log"
panel_bin="$PANEL_SOURCE/target/debug/lawn-panel"
[[ -x "$panel_bin" ]]
(
  cd "$COMPOSITOR_SOURCE"
  bash ci/with-toolkit-source.sh test --locked --lib --no-run --message-format=json
) 2> >(tee "$EVIDENCE_DIR/compositor-build.stderr" >&2) | tee "$EVIDENCE_DIR/compositor-build.jsonl"
# Do not guess the executable path or select an unrelated test binary.
compositor_test=$(python3 - "$EVIDENCE_DIR/compositor-build.jsonl" <<'PY'
import json,sys
executables=[]
for line in open(sys.argv[1]):
    try: m=json.loads(line)
    except json.JSONDecodeError: continue
    if (m.get('reason')=='compiler-artifact' and m.get('target',{}).get('name')=='lawn_compositor'
            and m.get('profile',{}).get('test') and m.get('executable')):
        executables.append(m['executable'])
assert len(executables)==1,executables
print(executables[0])
PY
)
[[ -x "$compositor_test" ]]
icd=$(find /usr/share/vulkan/icd.d -maxdepth 1 -name 'lvp_icd*.json' -print -quit)
[[ -n "$icd" && -f "$icd" ]]
grep -F vulkan_lvp "$icd"
{
  printf 'Panel source: '; git -C "$PANEL_SOURCE" rev-parse HEAD
  printf 'Compositor source: '; git -C "$COMPOSITOR_SOURCE" rev-parse HEAD
  printf 'Compositor Toolkit: '; git -C "$LAWN_TOOLKIT_CHECKOUT" rev-parse HEAD
  rustc --version
  sha256sum "$panel_bin" "$compositor_test" "$icd"
  cat "$fixture/patches.sha256"
} > "$EVIDENCE_DIR/inputs.txt"
# The fresh hosted container has no host Wayland/session bus. The actual
# test child receives only a private inherited socket; no DRM, seat or bus
# access. Drop all process capabilities and keep the test parent unprivileged.
private=$(mktemp -d)
trap 'rm -rf -- "$private"' EXIT
mkdir -m 700 "$private/home" "$private/run" "$private/config" "$private/cache" "$private/data" "$private/state"
chown -R 65534:65534 "$private"
runner=(setpriv --reuid=65534 --regid=65534 --clear-groups --bounding-set=-all --inh-caps=-all --ambient-caps=-all --no-new-privs env -i
  PATH=/usr/bin:/bin "TMPDIR=$private" "HOME=$private/home" "XDG_RUNTIME_DIR=$private/run" "XDG_CONFIG_HOME=$private/config"
  "XDG_CACHE_HOME=$private/cache" "XDG_DATA_HOME=$private/data" "XDG_STATE_HOME=$private/state" LANG=C.UTF-8
  "DBUS_SESSION_BUS_ADDRESS=unix:path=$private/run/no-session-bus" "DBUS_SYSTEM_BUS_ADDRESS=unix:path=$private/run/no-system-bus"
  LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless WGPU_BACKEND=vulkan "VK_DRIVER_FILES=$icd" "VK_ICD_FILENAMES=$icd"
  "LAWN_PANEL_E2E_BIN=$panel_bin" "LAWN_PANEL_E2E_ICD=$icd")
# Ensure every specifically enumerated regression actually exists and runs
# exactly once. A typo yielding libtest's "0 tests" is a hard failure.
"${runner[@]}" "$compositor_test" --list > "$EVIDENCE_DIR/test-list.txt"
while read -r mode name; do
  [[ "$name" =~ ^[[:alnum:]_]+(::[[:alnum:]_]+)*$ ]]
  grep -Fx "$name: test" "$EVIDENCE_DIR/test-list.txt"
  extra=()
  case "$mode" in
    normal) ;;
    ignored) extra+=(--ignored) ;;
    *) echo "invalid fixture mode: $mode" >&2; exit 1 ;;
  esac
  log="$EVIDENCE_DIR/${name##*::}.log"
  timeout --kill-after=5s 120s "${runner[@]}" "$compositor_test" --exact "$name" --nocapture "${extra[@]}" 2>&1 | tee "$log"
  grep -F 'test result: ok. 1 passed; 0 failed;' "$log"
done < "$fixture/tests.txt"
