#!/bin/bash
set -euo pipefail
# Public verification key only; no signing secrets or ambient key store.
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
install -d -m 700 gnupg
export GNUPGHOME="$PWD/gnupg"
fetch() {
  curl --fail --show-error --location --retry 3 --connect-timeout 15 \
    --max-time 120 --proto '=https' --output "$2" "$1"
}
key_commit=7fb03659716026df34d49bfa52c5d2af573cbbaf
key_fpr=DD1EA343BAFB854EF34E0C581E2775ADCC91BDEF
fetch "https://raw.githubusercontent.com/repo-medusa/cutefish/$key_commit/ci/cutefish-key.asc" key.asc
echo '1a45309921f7bf4204d26f9cec8d41350adb951e0bc8667fbb8d2820223de165  key.asc' | sha256sum --check --strict
gpg --batch --no-options --show-keys --with-colons key.asc | awk -F: -v fpr="$key_fpr" '
  $1=="fpr" { count++; if ($10!=fpr) exit 1 }
  END { if (count!=1) exit 1 }
'
gpg --batch --no-options --dearmor --output "$PWD/key.gpg" key.asc
base=https://repo-medusa.github.io/cutefish/x86_64
checked=0
while IFS=$'\t' read -r name version file sha; do
  [[ "$name" == cutefish-* && "$file" == "$name-$version-"*.pkg.tar.zst && "$file" != */* ]]
  fetch "$base/$file" "$file"
  fetch "$base/$file.sig" "$file.sig"
  printf '%s  %s\n' "$sha" "$file" | sha256sum --check --strict
  # Cryptographically verify the exact expected fingerprint in an isolated
  # public keyring. A missing/stale package fails, never silently falls back.
  gpg --batch --no-options --no-default-keyring --keyring "$PWD/key.gpg" \
      --status-fd 1 --verify "$file.sig" "$file" |
    awk -v fpr="$key_fpr" '$1=="[GNUPG:]" && $2=="VALIDSIG" && $3==fpr { ok=1 } END { exit !ok }'
  [[ "$(pacman -Qp "$file")" == "$name $version" ]]
  # Only the signed SDK's headers, libraries/CMake config and artwork
  # are necessary. Do NOT install the desktop packages (which would pull
  # real AccountsService, NetworkManager, PackageKit and other services).
  # Extract into this disposable build image; no package hooks, service
  # units, executables, D-Bus activation files, PAM config or user data.
  case "$name" in
    cutefish-toolkit)
      bsdtar -xf "$file" -C / usr/include usr/lib usr/share/locale
      ;;
    cutefish-framework)
      bsdtar -xf "$file" -C / usr/include usr/lib
      ;;
    cutefish-core)
      bsdtar -xf "$file" -C / usr/include/medusa
      ;;
    cutefish-icon-theme)
      bsdtar -xf "$file" -C / usr/share/icons
      ;;
    *) exit 1 ;;
  esac
  checked=$((checked+1))
done < /opt/reference/signed-packages.tsv
[[ $checked == 4 ]]
# Verify the extracted libraries can link in this Arch image before
# spending time compiling. A future incompatible Arch mirror revision fails.
for lib in /usr/lib/libcutefish-toolkit.so.1 /usr/lib/libcutefish-toolkit-base.so.1 /usr/lib/libcutefish-*-client.so; do
  [[ -e "$lib" ]] || continue
  linked=$(ldd "$lib")
  if grep -q 'not found' <<<"$linked"; then
    printf '%s\n%s\n' "$lib" "$linked" >&2; exit 1
  fi
done
test -f /usr/include/medusa/wallpaper/heic_asset.h
test -f /usr/lib/cmake/CutefishToolkit/CutefishToolkitConfig.cmake
test -f /usr/lib/cmake/CutefishClients/CutefishClientsConfig.cmake
# Exact font bytes used by the actual Lawn offscreen fixture. SHA256 pins
# were read from the verified Debian trixie signed package index. No font
# package or global Fontconfig settings are installed.
install -d /opt/reference/fixture-fonts
while IFS=$'\t' read -r filename sha; do
  [[ "$filename" == pool/main/*fonts-*.deb ]]
  dest=${filename##*/}
  fetch "https://deb.debian.org/debian/$filename" "$dest"
  printf '%s  %s\n' "$sha" "$dest" | sha256sum --check --strict
  ar p "$dest" data.tar.xz | tar -xJf - -C /opt/reference/fixture-fonts ./usr/share/fonts
done < /opt/reference/fonts.tsv
printf '%s  %s\n' \
  '89c3c497f618fdaa0b2d1e98fef93582f28c71debd2c4a8cdf41f190ced2909d' \
  '/opt/reference/fixture-fonts/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf' \
  'e83493c945848ecd4a9ad0f6d19164541a0d3e23a9c952304a00a46e00272ac5' \
  '/opt/reference/fixture-fonts/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf' | sha256sum --check --strict
# Record exact system package revisions for the run (Arch mirror updates are
# not source/published Cutefish dependency substitutions).
pacman -Q > /opt/reference/arch-packages.txt
cp /opt/reference/signed-packages.tsv /opt/reference/cutefish-dependency-archives.tsv
