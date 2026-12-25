# Standalone panel: compositor contract

This is a proposal for the interface between **Lawn Panel** and
**Lawn Compositor**, not a claim that these interfaces already work.
The panel owns the presentation of the global menu, status items, clock,
quick-settings UI. The compositor owns
authority over output placement, focus, stacking, surface roles, foreign
window identity, input, wallpaper sampling and rendering. System services are
owned by Lawn Framework, not the compositor or the panel.

## Source-backed current state

Observed compositor main snapshot:
[`555f0425c3670ca652300a49c1c64c121fb619d3`](https://github.com/os-medusa/lawn-compositor/tree/555f0425c3670ca652300a49c1c64c121fb619d3).

* [Native protocol modules](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/src/wayland/protocols/mod.rs)
  include main menu, status item, foreign toplevel list, background effect,
  xdg activation and image capture. They do not include layer-shell. No external panel host registration or consumer
  is present in that module.
* [cutefish-shell-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/protocols/cutefish-shell-v1.xml)
  is a trusted connection extension to xdg-shell, with **only** the desktop
  role. It has an output association and no-focus policy, but not a panel role.
* [cutefish-main-menu-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/protocols/cutefish-main-menu-v1.xml)
  is an app-facing producer protocol for per-toplevel main/dock menus,
  menu/item roles, state, children, will_open / ready, closed and activated.
  It does not export another client's menu to a standalone panel. Existing
  [ApplicationMenu](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/src/shell/menubar/application_menu.rs)
  and [AppMenusModel](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/src/shell/menubar/app_menus_model.rs)
  consume the authoritative focused window and internal menu model.
* [cutefish-status-item-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/protocols/cutefish-status-item-v1.xml)
  is an app-drawn surface role, not a pixmap protocol. It defines
  configure/ack, appearance/foreground, highlight, placed, input, and popup
  lifecycle. [StatusItem adapter](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/src/wayland/protocols/status_item.rs)
  is compositor-side; a client cannot own another client's surface.
* [MenuBarBackdrop](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/src/shell/menubar/menu_bar_backdrop.rs)
  already owns wallpaper-derived validity, mean color, style, contrast
  and change notification. The compositor owns the source pixels.
* [Port status](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/docs/port-status.md)
  describes internal models (including status items, focus-driven menu and
  wallpaper/panel composition). It is not a standalone wire API; the
  [README](https://github.com/os-medusa/lawn-compositor/blob/555f0425c3670ca652300a49c1c64c121fb619d3/README.md)
  declares its experimental no-DRM executable is not a rendered desktop.

## 1. Shell surface and outputs

Implement **`zwlr_layer_shell_v1`** for interoperable surface placement.
The panel uses a top layer surface, TOP | LEFT | RIGHT, 32 logical-pixel
height, zero requested width (opposite anchors select compositor-configured width), exclusive zone 32, no keyboard interactivity. Configure / ack,
fractional scale, viewport, output association, hotplug and exclusive-zone
updates belong to the compositor. The initial GPUI client already creates
this real role on the same Wayland queue; no second connection, forced
global xdg coordinates or compositor-specific application-name allowlist.

Define session policy for one primary panel or a panel per enabled output;
output removal destroys its role, releasing reserved space. The current
client is a single default-output panel. Later per-output reconciliation
must observe the output events, keep identities for active surfaces, and
never duplicate reservation or continuously reposition/redraw. Compositor
retains fullscreen/lock-screen ordering and must allow popups under the bar
through layer-shell's popup parenting, with valid input serials. GPUI Fast also supports popup parenting from layer-shell windows, but keyboard navigation/focus restoration is an explicit separate requirement; the initial non-focusable panel claims neither.

## 2. Active application and global menu

Preserve app-side main-menu, GTK application-menu and D-Bus menu producers
unchanged. Export a **trusted panel consumer** of the existing MenuModel,
with seat + output scoped focused-toplevel identity, application label,
revisioned tree snapshots/incremental changes, and opaque action handles.
Use restricted ext-foreign-toplevel-list for identity/metadata where
appropriate: it does not convey activation or privileged control by itself.
Never infer focus from PID/window title or use xdg-activation to force focus
on a foreign window.

Opening a menu routes will_open / ready through authoritative menu lifetime;
closing and selecting send closed / activated with current serial and
generation. Reject stale identity, stale revision, disabled/hidden item
and wrong-seat activation. Atomically replace menus when focus changes and
coalesce events before repaint. On disappearance, clear menu and close
popups. The panel renders and sends semantic action requests only; it must
never synthesize application keyboard shortcuts. Standard D-BusMenu can
be consumed separately where the legitimate service is discoverable; do not
expose arbitrary process D-Bus addresses.

## 3. Status items, tray and app-owned surfaces

For conventional D-Bus StatusNotifierItem/StatusNotifierWatcher and
D-BusMenu, panel can be an independent host using the standard D-Bus
interfaces and subscribe to changes (including owner loss), no polling.

For existing Cutefish status-item Wayland producers, **do not move the
foreign wl_surface into another client**, export raw pointers, copy
textures, duplicate compositor or reconstruct content with capture.
The compositor retains the role, buffer ownership and direct input routing.
Introduce a capability-gated panel host/slot protocol: enumerate opaque
item identity and size constraints; panel proposes/commits its own
surface-local layout slots; compositor validates ownership, available
bounds, output and scale, places native items in its own scene,
routes configure/ack/appearance/placed, reserves room and translates
popup anchoring in the same coordinate space. Ensure panel never covers
the item input region. Retain item ordering and popup/serial rules,
including immediate unplacement and dismissal on teardown. No item pixels
or foreign surface handles need cross process. Revise atomically with
output resize, theme, panel/producer death and re-registration.

## 4. Appearance

Virtual desktops are deliberately not a visible panel feature.

Reuse existing compositor backdrop judgment: it supplies trusted per-output
panel presentation state and foreground, with a revision and explicit
unavailable state. Keep wallpaper textures/contrast, actual fullscreen or
maximized coverage, transparency and effect rendering in the compositor.
Normal appearance follows configured dark/light/system theme. When the compositor uses a wallpaper-derived accent, it presents the user's desired **colored top → transparent bottom** gradient
behind the panel, not a panel-side screenshot or guess. For covering
maximized windows, the requested fully opaque **pure black #000000** backdrop
with light foreground, no gradient and no blur is compositor policy, not
an extra user setting. Preserve the distinction between a maximized window
on one output and actual fullscreen hiding the panel. Changes must be
output-local, atomic with compositor work-area/stack changes and emit only
when meaningful. Use existing ext-background-effect where applicable for
blur region and fractional scaling, but never request blur in the opaque
maximized state.

The panel follows the shared Framework Appearance client and Toolkit palette, falling back to GPUI platform appearance; it uses an opaque neutral palette; it does **not** claim wallpaper or maximized-window state. No
artificial gradient, fake transparency or false black override.

## 5. Shared system services, clock and security

Existing desktop service integration is now implemented separately through
pinned Toolkit/Framework APIs; see [service integration](service-integration.md).
This includes UPower, PowerProfiles, NetworkManager, BlueZ, appearance, TimeDate,
Brightness, native audio and conventional D-Bus tray. No system service logic is to be copied
into compositor. The active keyboard-layout indicator needs the compositor's
actual input/seat layout state; provide a versioned, seat-scoped subscribe
and select API for the current layout and available layouts, matching the
existing keyboard configuration, not a guessed layout. Keep the Settings
link for configuring layouts. Existing clock format uses ICU native skeletons;
use shared locale formatting when a reusable API is exposed. No new workspace
panel UI is requested.

Session launches each privileged shell component with distinct capabilities
bound to its actual Wayland connection, never UID, PID, namespace or
claimed app ID. Restrict menu/control/slot privileges independently, revoke
on disconnect, validate serials, clean up popup/role/output lifetimes, and
do not expose unrelated clients' windows or UI data.

Native production acceptance: client socket tests for layer geometry,
exclusive zones, output changes and protocol errors; two application/menu
fixture clients for focus change and stale actions; status item configure,
resize, input, popup, removal and security; keyboard layout and appearance
batches; real compositor Wayland smoke, fullscreen/maximization, hotplug,
fractional scaling and battery-idle measurements. Disable the old in-process
panel when standalone ownership is activated; never run both authoritative
panels. No other repository is changed by this initial implementation.
