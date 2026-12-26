# Toolkit popup host and native Panel boundary

Source baseline: Lawn Panel `f88f307fd1ea2799f368b933fccc700be277fa67`
(tree `ee6af7051131c5b615cef3afb95de1f0bc04d7be`), original Cutefish MenuBar
reference `b9331feaf41b332672d4f0d4302056552a5a8323`. The shared Toolkit
popup host is built on the exact gpui-base **1.1.0** registry archive
(SHA-256 `3de2f30a2c48143ede7656e7aab45684e39734f2f9eb087f4df2c71ac520c594`)
with default features disabled and its `gpui-fast` engine selected. The
original popup qualification Toolkit pin was `9e2d0205f2badf41cc1e26e2625b0b4f568cca46`
(tree `64f41d0bf768b60b247cd277d0439efd68248e94`), based on the separate
Scroller parent `f1c783295575396d22fda9a17598a3786def0d5c`. The
Panel keeps GPUI Fast **0.1.24**, including its exact existing Linux
archive/patch, not a new combined Linux backend patch. The separate
Toolkit Wayland axis-stop compatibility patch is not applied or modified by
this Popup migration; any consumer patch composition and paged native
gesture qualification is separate. No second GPUI runtime or gpui-component
is introduced.

The account badge follow-up pins client Toolkit `2fb00135b617438773b1311426ea1bd83b1b1967`
(tree `bb4c03231703c4f61febe35574c60a824dd8d18d`). Its shared
`account_badge` preserves the 16px color backing, local GPUI image loader,
cover crop and the existing parent click/selected-plate logic. The historical
popup qualification applies to the original pin above; the independently
pinned compositor fixture is not changed.

The exact gpui-base Apache 2.0 license and Longbridge notice are retained
in [LICENSES](../LICENSES/gpui-base-Apache-2.0.txt); existing MIT,
BSD-3-Clause and asset notices remain unchanged.

## Why an overlay is not a native Panel popup

The gpui-kit [Popup](https://github.com/longbridge/gpui-kit/blob/8f42b98ebe43f4477dd593c121284f19313b1bc3/crates/base/src/popup.rs)
primitive measures a trigger, resolves an anchor and paints deferred content
inside a logical window; its [PopoverState](https://github.com/longbridge/gpui-kit/blob/8f42b98ebe43f4477dd593c121284f19313b1bc3/crates/base/src/popover.rs)
also handles logical focus capture/restoration and deferred interactions.
These are useful to Toolkit's own deferred UI. They are not a Wayland
popup transport or seat authorization. A 32px layer-shell Panel cannot
substitute an in-window deferred overlay for an actual native popup, and
the native pointer-only menus must not take a synthetic focus/grab.

The Panel now consumes Toolkit's common **native popup options factory**,
not the deferred popover. Source-specific dimensions, fitted workarea,
panel-local anchors, menu overlap, body material and views stay owned by
Panel. The factory passes the actual GPUI parent handle and exact logical
rectangle, dimensions, anchor/gravity, offset and constraint flags into
`WindowKind::AnchoredPopup`, preserving transparent background, no titlebar,
no focusing/grab, no user resize or minimize. No caller synthesizes an
absolute compositor-global position.

| Panel popup | Source controller and native attachment |
|---|---|
| Calendar | CalendarPopup → PointerPopup; right-aligned bottom anchor, fitted height |
| Notification Center | NotificationCenter → PointerPopup; right-aligned bottom anchor, actual workarea offset/height instead of the generic gap; notification authority separate |
| Control Center / Wi-Fi / Bluetooth / sound / battery details | Panel → PointerPopup; measured left-aligned entry, output-local margin/clamp and fitted height; queued page switch waits previous exact close |
| User and keyboard menus | Panel → PointerPopup; measured left anchor; keyboard owner remains the actual native advertised layouts |
| Application menu | Panel → PointerPopup; current revision/verified top row and measured anchor; native pointer press on the actual popup for leaf action |
| StatusNotifier menu | Panel → PointerPopup; actual unique owner/path/new menu generation and measured anchor; D-BusMenu worker revalidation |
| Application/SNI nested submenu | Same native helper, actual **parent popup** handle, row rectangle, source 2px overlap, flip/slide flags; typed remote submenu lifetime/lease stays in its view |

Ordinary top popups retain `SLIDE_X | FLIP_Y` without `RESIZE_Y`, keeping
the measured-height/scrolling workaround for the earlier Lawn positioner.
Submenus retain `FLIP_X | SLIDE_X | SLIDE_Y`. These are logical pixels
even on fractional scale; the compositor still owns final placement.
The original asset files, popup radius/palette/body/glass material, row
layout, level controls, scrolling and frame/effect code were not replaced.

## Native lifecycle and authority retained

- The sole existing Panel `PopupGate<AnyWindowHandle>` serializes
  Closed/Opening/Open/Closing/Dead, consumes exact close acknowledgements,
  cancels/reinstates a pending open without a second role and fences late
  completion after parent retirement. `PointerPopup` uses GPUI's actual
  async `open_window`, exact `on_window_closed` and entity release
  subscriptions. Parent notification is deferred after the GPUI effect
  cycle; closing a child cannot re-lease its currently borrowed owner.
- A repeat **click** also cancels a same-key *queued* Control Center page
  or application-menu title before its deferred open is consumed. A hover
  or remote prepare remains idempotent: the first explicit click joining
  a queued or opening prepared title confirms it, while a subsequent click
  cancels it; an already visible title retains its normal click-toggle.
  Compatible lazy revisions preserve that click intent.
  Stale revision/generation and actual closing/late-open protection remain
  unchanged.
- The unchanged GPUI Fast Linux native implementation constructs a real
  xdg_surface/xdg_popup, attaches it to the actual layer surface via
  `get_popup` (or its actual xdg parent for nested menus), forwards
  logical positioner constraints, takes no fabricated grab/seat/serial,
  handles compositor configure size and xdg_surface ack, and handles
  PopupDone/parent teardown. Native geometry and resize still belong to
  the platform connection; no second Wayland connection or polling.
- Application menu leaf activation still uses the one-use native press
  authority of the configured popup, matching the current supervised
  layer. The service snapshots/revision, submenu lease, output/seat
  revocation, material authorization and actual role loss remain in their
  exact existing code. The original fallback body color is used if
  material cannot be established; no synthetic glass or physical
  presentation acknowledgement.

The historical real native subprocess gate remains separate
([contract](compositor-contract.md), [fixture](../ci/native-e2e/README.md)).
A GPUI headless multi-window interaction, raw socketpair protocol test
or equivalent options contract is not automatically proof of a new real
Wayland/compositor/hardware run.

## Local verification of the exact combined candidate

Verified Rust 1.100.1 and the exact combined Toolkit commit/tree above,
the existing Framework source and its one declared sibling-path rewrite,
the exact locked GPUI archive and Panel native patch. The lock retains all
699 original package identities/checksums and adds 31 (including gpui-base);
the resolved graph has only GPUI Fast 0.1.24. Missing native development
libraries, Clang resource headers and CPU Vulkan lavapipe were supplied in
a disposable extracted SDK from the verified signed Debian archive, not
installed in the host. No user display, session/system bus or hardware used.

- Default features plus visual-capture compiled the actual Panel and
  passed **81** available tests (48 library, 31 GUI, 2 CLI). The raw
  anonymous socketpair tests exercised the actual protocol, exact material
  fallback and idle EOF/revocation. The GPUI multi-window test exercises
  both delivered rapid pointer releases, first-click confirmation of a
  hover/remote-prepared title before and during async opening, switching widgets without entity
  reentry, external close, nested submenu closure preserving the parent,
  reopening and parent retirement. Requested logical native geometry/flags
  match the previous source options at 1x, 1.5x, 2x.
- Three existing private D-Bus daemon tests actually failed in this cloud
  environment because AF_UNIX socket creation returned EPERM
  (`media::tests::real_private_bus_enumeration_capabilities_metadata_and_replacement`,
  `deliveries_replacement_sender_isolation_action_expiry_and_clear`,
  `existing_name_is_never_replaced_and_preview_never_claims`).
  They are separately recorded as environment-blocked, not passed or
  weakened; the feasible replay excluded exactly those three. Two existing
  tray bus tests remain explicitly ignored. Actual anonymous memory/socketpair
  service tests passed.
- The separate no-default-features visual-capture binary lane passed
  **21/21**, including the two real Control Center layout tests (uncapped
  content fitting, scrolling to the bottom and model-change resize) and
  repeated the popup interaction tests. The default-feature lane additionally
  exercised the actual notification center scroll reachability. The
  unchanged visual capture harness passed **30 scenarios, 39 actual
  offscreen renders** (9 white-backdrop alpha measurements) using CPU
  Vulkan; an independent repeated capture was byte-identical. These are actual client-side rendering/interaction observations,
  not a new C++ reference image comparison or physical blur/KMS proof.
- The pinned native server fixture has not been executed against this new
  binary. Its previous hosted baseline f88f307 passed; the client pin,
  clean source verification and evidence identities are synchronized for a
  feature-branch qualification run, remaining independent of the server
  fixture pins. The existing Check workflow also exercises the pointer
  interaction tests with default/native features, in addition to the
  no-default visual-capture lane; Native Panel integration now triggers
  on the separate popup/gpui-base branch without a main merge.
  Native tall edge-popup visibility, child-only popup dismissal on the
  actual compositor, physical scaling/glass, and native idle frame counts
  still require that qualification. No remote workflow, merge or deployment
  was started here.
