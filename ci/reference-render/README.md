# Original Cutefish reference capture (independent CI)

This optional hosted workflow validates actual original C++ MenuBar rendering
from `os-medusa/cutefish-compositor@b9331feaf41b332672d4f0d4302056552a5a8323`.
It does not change that repository, use a user's desktop, distribute packages,
or gate normal Panel builds. The workflow runs on a main push touching its own
files and can also be manually dispatched. It is capped at 45 minutes.

The existing original workflow used upstream dependencies and failed for the
Medusa-only HEIC header. The current signed Cutefish archive feed revision
`7fb03659716026df34d49bfa52c5d2af573cbbaf` includes exact compatible toolkit,
framework, core and icon archives. The workflow locks each public archive
SHA256 and detached signature to the pinned repository public key, then
extracts only SDK headers, libraries/CMake metadata, locales and artwork in
its disposable Arch image. It does **not** install the desktop packages or
real AccountsService, NetworkManager, PackageKit, login or power daemons.
Native library dependencies come from signed official Arch repositories;
their exact installed package versions are recorded. The official base image
digest, original source revision, public key hash and archive hashes are fixed.
If exact archives disappear or system library ABI changes, it fails rather
than silently selecting a different source version or dependency.

The original single CMake test target is compiled in a network-disabled,
nonroot, capability-dropped container. Execution uses the original real
GoogleTest executable in a similarly isolated container, private HOME/XDG,
two private session/system D-Bus brokers with no service activation directories,
no original host display or hardware, and fixed synthetic service values. Noto Sans and fallback font bytes use the
exact same SHA256-pinned Debian font archives as the actual Lawn cloud
fixture, in a private Fontconfig path; no global font settings are changed.
It runs the existing original geometry and gradient tests plus the capture-only
exporter. The exporter is the sole applied source patch.

Successful artifact `cutefish-reference-b9331fea` contains original test XML,
60 real window/content PNGs (30 scenarios at 1/1.5/2x), source layout dumps and
measured right-strip rectangles, package versions and hashes. Only a successful
strict validation writes `reference-result.txt`. A failed run may retain
partial diagnostic images/logs; these are not qualified references.

Compare with real Lawn opt-in visual-capture evidence:

```sh
python3 ci/reference-render/compare-reference.py original-evidence lawn-evidence \
  --output original-vs-lawn.json
```

The comparison measures actual background/gradient-alpha deltas,
checked-plate geometry, right opaque status glyph/label ink bounds, position
delta, aligned pixel MAE/shape IoU. The original left menu/account fixture
does not supply identical application data, so whole-strip pixel parity is
not claimed. A tolerance pass does not establish exact glyph/text pixels or
native Wayland placement, blur, popup behavior or physical GPU qualification.

Local preflight: the capture-only original test translation unit is
syntax-checked against the exact verified archive C++ headers. The cloud
environment lacks native private AF_UNIX sockets (EPERM) and its glibc 2.41
cannot load signed original toolkit's required GLIBC_2.44. The hosted build
and real source rendering are still unexecuted until the workflow runs.
