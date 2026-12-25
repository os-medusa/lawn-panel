#!/usr/bin/env bash
# Deterministically prepare the narrow, unvendored GPUI Fast Linux 0.1.24
# extension against the exact official crate archive. Never edit Cargo's cache.
set -euo pipefail
cd "$(dirname "$0")/.."
version=0.1.24
crate=gpui-fast-linux
checksum=6cc51a31e5e6ced7a24010af692016d99c3748c5aaa00873e6f9179dd94e24ec
patchfile="$PWD/patches/$crate-$version-panel-native.patch"
dest="$PWD/deps/$crate"
mkdir -p deps
tmp=$(mktemp -d "$PWD/deps/.gpui-native.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
archive="$tmp/$crate-$version.crate"
if [[ -n "${GPUI_FAST_LINUX_ARCHIVE:-}" ]]; then
  cp -- "$GPUI_FAST_LINUX_ARCHIVE" "$archive"
else
  # A trusted checksum, not the cache filename, authenticates the archive.
  shopt -s nullglob
  for cached in "${CARGO_HOME:-$HOME/.cargo}"/registry/cache/*/"$crate-$version.crate"; do
    if [[ "$(sha256sum -- "$cached" | cut -d ' ' -f1)" == "$checksum" ]]; then
      cp -- "$cached" "$archive"
      break
    fi
  done
  shopt -u nullglob
  if [[ ! -e "$archive" ]]; then
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
      "https://static.crates.io/crates/$crate/$crate-$version.crate" -o "$archive"
  fi
fi
printf '%s  %s\n' "$checksum" "$archive" | sha256sum --check --status || {
  echo "Refusing GPUI Fast archive with unexpected SHA-256" >&2; exit 1;
}
mkdir "$tmp/source"
# The byte-exact archive was authenticated above. Unpack only its single crate
# directory into the disposable source directory.
tar -xzf "$archive" --strip-components=1 --no-same-owner --no-same-permissions -C "$tmp/source"
patch --batch --forward --fuzz=0 -p1 -d "$tmp/source" < "$patchfile"
if [[ -L "$dest" ]]; then
  echo "Refusing symlink at $dest" >&2; exit 1
elif [[ -e "$dest" ]]; then
  # Permit exact already-prepared copies, never replace unrelated changes.
  diff -qr -- "$tmp/source" "$dest" || {
    echo "Refusing unrelated changes to $dest; move the directory aside and rerun" >&2
    exit 1
  }
else
  mv -- "$tmp/source" "$dest"
fi
