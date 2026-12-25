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
output leave retires authority and pending effects. The stock client remains
usable as an ordinary panel/preview with the source opaque fallback.

## Still separate

The existing public Keyboard1 owner supplies actual advertised layouts;
volume, brightness, account, appearance, Bluetooth, network and SNI use
their real existing native owners. Advanced source popup refraction/frost/
morph/Look, actual recording and source session-power authority require
further narrow integration. No fake recording, forced blur, wallpaper
sampling, app-name guess or clipboard/capture grant.

Tests include real raw Wayland socketpair protocol transactions, actual
source SVG and WGPU captures, and exact isolated service memory-peer tests.
The actual supervisor/Panel subprocess and physical/native compositor
rendering are separate end-to-end gates, not implied by source-only tests.
