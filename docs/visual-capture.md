# Panel source-style visual qualification

The fixture calls the production `panel_strip`, `symbols`, and localized clock
formatting; it supplies fixed synthetic service values, not a second bar
implementation. It never connects to a display, session/system D-Bus, or real
hardware.

Prepare dependencies with `scripts/prepare-deps.sh` (optionally passing
`LAWN_PANEL_TOOLKIT_REV` to reproduce a recorded revision) and use Rust
1.101.0. The normal GUI development stack is required, including ICU and
Fontconfig. On the isolated Linux runner additionally install
`mesa-vulkan-drivers`, `fonts-noto-core`, and `fonts-dejavu-core`. Select the
software lavapipe ICD, not a host physical GPU.

```sh
runtime=$(mktemp -d)
chmod 700 "$runtime"
icd=$(find /usr/share/vulkan/icd.d -maxdepth 1 -name 'lvp_icd*.json' -print -quit)
test -n "$icd"
env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u XAUTHORITY \
    -u DBUS_SESSION_BUS_ADDRESS -u DBUS_SYSTEM_BUS_ADDRESS \
    XDG_RUNTIME_DIR="$runtime" VK_DRIVER_FILES="$icd" VK_ICD_FILENAMES="$icd" \
    LIBGL_ALWAYS_SOFTWARE=1 EGL_PLATFORM=surfaceless \
    CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
    cargo run --locked --no-default-features --features visual-capture \
        --example visual-capture -- "$PWD/panel-visual-evidence"
```

Use a new, empty evidence directory. Nonzero exit is a failed qualification
and any preceding PNGs are diagnostic only. The expected output comprises 30
source-style scenarios (10 appearance states at 1x, 1.5x, 2x) plus 9 real
white-backdrop images for gradient measurements, `captures.tsv` and
`fixture.txt`. The renderer is GPUI Fast's real WGPU headless renderer. This
pinned implementation clears an opaque black target, so its PNG alpha is not
surface transparency. Gradient checks render the actual same production scene
over black and white and measure alpha from Cwhite-Cblack. Both raw composite
captures are retained; no transparent PNG is invented. Checked status plate
bounds/color are measured from actual checked/unchecked pixel differences.

## Original-source reference comparison

Reference is os-medusa/cutefish-compositor b9331feaf41b332672d4f0d4302056552a5a8323.
The existing original MenuBarViewTest validates 1440x32 and 40x32 status row,
34x24 checked plate, and captures true gradient alpha at 1, 1.5, 2 scales.
The separate `cutefish-panel-reference-b933.patch` is an optional exporter of
actual original test-window and content-view captures; it must run against
that exact original C++ test target in a disposable environment with private
HOME, XDG runtime, session and system bus addresses and no physical devices.
The exporter is not a rendered reference or a production change. Use matching
fonts and fixture inputs. Compare only matching regions if fixture app/tray
state differs.

```sh
# Raw original capture; for opaque states both data can be ordinary RGBA.
python3 scripts/compare-panel.py original-content.png lawn-opaque.png \
    --regions source-measured-regions.json --json opaque-measurements.json
# Gradients: original raw content RGBA vs actual Lawn black + white captures.
python3 scripts/compare-panel.py original-content.png lawn-gradient-black.png \
    --actual-white lawn-gradient-white.png \
    --regions source-measured-regions.json --json gradient-measurements.json
```

Regions are pixel rectangles measured on the actual reference at each scale,
with fields `name,x,y,width,height` and optional `max_mae,max_alpha_mae`.
The paired comparator reports gradient alpha estimates, black/white composite
errors, channel spread, and a measured difference heatmap. Source-contract
assertions and actual GPUI screenshots do not alone establish pixel-identical
Qt/GPUI text rasterization, desktop interaction, Wayland layer placement,
exclusive zones, blur, popups, or physical GPU behavior. These remain separate
native Wayland/compositor and original-reference qualification gates.
