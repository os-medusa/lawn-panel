# External Panel and current compositor contract

The production Panel uses actual layer-shell (top, opposite horizontal
anchors, 32 logical-pixel exclusive zone, no keyboard focus). A given source
Wayland connection is either supervised by the Lawn compositor, or an ordinary
client. A namespace, app-id, raw surface address or environment variable is
not authorization. The native client guest attaches to the already-owned
GPUI Wayland connection and event loop; no second connection, independent
read loop, blocking registry roundtrip or invented pointer serial.

## Source-pinned native client

- `cutefish_panel_appearance_v1`: all-output atomic replacements, only the
  actual uniquely entered live output is painted; authorized empty snapshots
  block private UI and notifications. Flat/translucent/gradient/maximized
  are distinct paints. Pure black maximized never enables blur.
- `cutefish_global_menu_v1`: atomic current revision/tree, actual top-level
  titles and native pointer-only popup, real one-use post-snapshot left press
  from its exact native surface. Menu opens may prepare lazy subtrees; leaf
  activation is never synthetic. Owner/revision changes retire stale views.
- `lawn_status_host_v1`: exact actual mapped layer role from the native
  platform wrapper, one live host, positive measured area sent only following
  successful matching presentation. No stale geometry promotion after a draw
  failure or output leave. The compositor packs and routes real item
  surfaces; the panel draws only its own highlight plates and measured slot.
- `lawn_layer_overview_manager_v1`: optional declarative overview policy.
  The Panel opts into hide on its own configured layer-shell role, once per
  manager and role. The GPUI-owned native connection supplies the exact typed
  surface, not a guessed object ID. There is no extra socket, timer, render
  loop, appearance dependency or registry roundtrip. The compositor owns
  visibility and restoration; a missing global leaves previous behavior
  unchanged, and a replacement manager or layer gets a fresh declaration.
- `cutefish_surface_blur_v1`: the exact pinned Toolkit schema, using the
  existing guest queue. For the default Control Center and ordinary detail
  panels, the actual configured transparent native popup must descend from
  the exact live Panel layer. The full measured logical viewport must match
  the popup extent, and original rounded body/material requests precede
  GPUI's ordinary next surface commit. Only a successfully queued/flushed
  request allows the body to be transparent; no duplicated client tint.
  Otherwise the original opaque source color is used. Appearance/seat
  revocation, reduce-transparency, geometry mismatch and global withdrawal
  clear effects where the native surface is still live. The public protocol
  has no applied or physical-presentation acknowledgement.

Current released compositor `ea549f9b44c1774728876da82c3249c24222059e`'s
status host starts producer configuration/metadata only after receiving an
area. An external panel cannot know the required width first. The client
therefore binds metadata-only and waits instead of inventing a pixel or
oversized blank area. A narrow server two-phase bootstrap prerequisite is
needed for actual status surface placement. This is distinct from the
already implemented live appearance and menu protocol.

The native platform extension is the exact verified GPUI Fast 0.1.24 Linux
crate plus the minimal audited source patch in `patches/`, prepared from the
official locked archive into ignored `deps/`. The host retains its normal
window, Wayland queue/read, frame and effect ownership. Layer destruction or
output leave retires authority and pending effects. Actual terminal native
role/transport loss retires the guest queue before app shutdown and closes the
Panel, while an empty secure snapshot/output leave or absent grants on a live
ordinary layer do not themselves terminate the process. No polling or new
connection checks are used to infer compositor lease revocation. The stock
client remains usable as an ordinary panel/preview with the source opaque
fallback.

## Still separate

The `ru.medusium.lawn.Keyboard1` owner supplies actual advertised layouts;
volume, brightness, account, appearance, Bluetooth, network and SNI use
their real existing native owners. MPRIS uses the actual standard session
player protocol. Custom Look/presence/frost/morph, separate module and
notification multi-glass geometry, slider knob glass, actual recording and
source session-power authority require further narrow integration. No fake recording, forced blur, wallpaper
sampling, app-name guess or clipboard/capture grant.

Tests include actual raw Wayland socketpair protocol transactions (including
idle peer EOF), source SVG/WGPU captures, and isolated service memory-peer
tests. Against the pinned headless compositor with the local two-phase
bootstrap prerequisite, the preceding production Panel binary was actually
started on the inherited supervised socket: a 1920×32 layer, real buffered
producer placement, actual focused application popup and exactly one pointer
leaf action, seat withdrawal and re-admission all passed. An idle killed
server-side transport retained its backend socket, so lease-drop-only child
exit was not established on that server. The production supervisor
independently revokes, terminates and reaps its child. With the narrow server
EOF compatibility fix in the isolated pinned source checkout, the current
production Panel also passed all three full real subprocess modes:
production revocation/terminate/reap, cooperative lease-only EOF and actual
terminal server shutdown (both cooperative exits were code 0, not signaled).
All three verified exact backend, layer, status and menu retirement. The
[optional source CI fixture](../ci/native-e2e/README.md) reproduces that gate
against the exact source and compatibility patches, which are not yet in the
released compositor. Physical compositor/backdrop rendering remains separate.
