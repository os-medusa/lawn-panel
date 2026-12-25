#!/bin/bash
set -euo pipefail
# Invoked in a network-none, nonroot, cap-drop=ALL container with no host
# display, hardware, home, credentials or bus mounts. The original CTest's
# nested isolation launcher is unnecessary here; run its real test binary.
[[ $(id -u) != 0 ]]
[[ -z ${DISPLAY-} && -z ${WAYLAND_DISPLAY-} && -z ${WAYLAND_SOCKET-} ]]
[[ -z ${DBUS_SESSION_BUS_ADDRESS-} && -z ${DBUS_SYSTEM_BUS_ADDRESS-} ]]
umask 077
runtime=$(mktemp -d /tmp/lawnref.XXXXXXXX)
export HOME="$runtime/home"
export XDG_RUNTIME_DIR="$runtime/run"
export XDG_CONFIG_HOME="$runtime/config"
export XDG_CACHE_HOME="$runtime/cache"
export XDG_DATA_HOME="$runtime/data"
export LANG=C.UTF-8 LC_ALL=C.UTF-8 TZ=UTC
export LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless
export FONTCONFIG_FILE=/opt/reference/fonts.conf
mkdir -m 700 "$HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
mkdir -p /evidence/captures
session_pid= system_pid=
cleanup() {
  [[ -z "$session_pid" ]] || kill "$session_pid" 2>/dev/null || true
  [[ -z "$system_pid" ]] || kill "$system_pid" 2>/dev/null || true
  [[ -z "$session_pid" ]] || wait "$session_pid" 2>/dev/null || true
  [[ -z "$system_pid" ]] || wait "$system_pid" 2>/dev/null || true
  rm -rf -- "$runtime"
}
trap cleanup EXIT
for bus in session system; do
  # No service directories/includes: never autoactivate real desktop/system
  # services. This broker serves synthetic fixture clients only.
  cat > "$runtime/$bus.conf" <<BUS
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>$bus</type>
  <listen>unix:path=$XDG_RUNTIME_DIR/$bus.sock</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS
  dbus-daemon --config-file="$runtime/$bus.conf" --nofork --nopidfile --nosyslog \
      >"/evidence/$bus-bus.log" 2>&1 &
  printf -v "${bus}_pid" '%s' "$!"
  for attempt in {1..100}; do
    [[ ! -S "$XDG_RUNTIME_DIR/$bus.sock" ]] || break
    kill -0 "$!" || exit 1
    sleep 0.05
  done
  test -S "$XDG_RUNTIME_DIR/$bus.sock"
  dbus-send --bus="unix:path=$XDG_RUNTIME_DIR/$bus.sock" --print-reply \
      --dest=org.freedesktop.DBus /org/freedesktop/DBus \
      org.freedesktop.DBus.ListNames >>"/evidence/$bus-bus.log"
done
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/session.sock"
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/system.sock"
export LAWN_PANEL_REFERENCE_DIR=/evidence/captures
export LAWN_PANEL_REFERENCE_CLOCK='Fri Dec 25  09:41'
cp /opt/reference/arch-packages.txt /opt/reference/cutefish-dependency-archives.tsv /opt/reference/fonts.tsv /evidence/
font=$(fc-match -f '%{file}' 'Noto Sans')
test "$font" = /opt/reference/fixture-fonts/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf
fc-match -f '%{file}: %{family} %{style}\n' 'Noto Sans' > /evidence/font.txt
sha256sum "$font" >> /evidence/font.txt
printf '%s\n' b9331feaf41b332672d4f0d4302056552a5a8323 > /evidence/source-revision.txt
timeout --kill-after=10s 180s /build/tests/shell/menubar_view_test \
  --gtest_color=no \
  --gtest_filter=MenuBarViewTest.ItemsAbutTheEdgeAndEachOther:MenuBarViewTest.LawnPanelReferenceExport:MenuBarViewTest.GradientFadesTheSelectedTintAllTheWayToTransparent \
  --gtest_output=xml:/evidence/original-tests.xml
python /ci/verify-reference.py /evidence
