# Standalone panel: compositor contract

This is a proposal for the interface between **Lawn Panel** and
**Lawn Compositor**, not a claim that these interfaces already work.
The panel owns the presentation of the global menu, status items, clock,
workspace controls and eventual quick-settings UI. The compositor owns
authority over output placement, focus, stacking, surface roles, foreign
window identity, input, wallpaper sampling and rendering. System services are
owned by Lawn Framework, not the compositor or the panel.

## Source-backed current state

Observed compositor main snapshot:
[`153f2e020b1b45b7ee1b69b33e3b68c94419957a`](https://github.com/os-medusa/lawn-compositor/tree/153f2e020b1b45b7ee1b69b33e3b68c94419957a).

* [Native protocol modules](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/src/wayland/protocols/mod.rs)
  include main menu, status item, foreign toplevel list, background effect,
  xdg activation and image capture. They do not include layer-shell or
  workspace management. No external panel host registration or consumer
  is present in that module.
* [cutefish-shell-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/protocols/cutefish-shell-v1.xml)
  is a trusted connection extension to xdg-shell, with **only** the desktop
  role. It has an output association and no-focus policy, but not a panel role.
* [cutefish-main-menu-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/protocols/cutefish-main-menu-v1.xml)
  is an app-facing producer protocol for per-toplevel main/dock menus,
  menu/item roles, state, children, will_open / ready, closed and activated.
  It does not export another client's menu to a standalone panel. Existing
  [ApplicationMenu](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/src/shell/menubar/application_menu.rs)
  and [AppMenusModel](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/src/shell/menubar/app_menus_model.rs)
  consume the authoritative focused window and internal menu model.
* [cutefish-status-item-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/protocols/cutefish-status-item-v1.xml)
  is an app-drawn surface role, not a pixmap protocol. It defines
  configure/ack, appearance/foreground, highlight, placed, input, and popup
  lifecycle. [StatusItem adapter](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/src/wayland/protocols/status_item.rs)
  is compositor-side; a client cannot own another client's surface.
* [MenuBarBackdrop](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/src/shell/menubar/menu_bar_backdrop.rs)
  already owns wallpaper-derived validity, mean color, style, contrast
  and change notification. The compositor owns the source pixels.
* [Port status](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/docs/port-status.md)
  describes internal models (including status items, focus-driven menu and
  wallpaper/panel composition). It is not a standalone wire API; the
  [README](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/README.md)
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

## 4. Workspaces and appearance

Use standard `ext_workspace_manager_v1` (ext-workspace-v1) when implemented,
with compositor-owned groups/workspace state, names, output membership,
activation and done/removed transaction boundaries. Expose only approved
operations; a read-only display does not require management authority.
No duplicate workspace database in panel.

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

The first panel has only GPUI platform appearance and an opaque neutral
palette; it does **not** claim wallpaper or maximized-window state. No
artificial gradient, fake transparency or false black override.

## 5. Shared system services, clock and security

Do not put audio/network/power logic inside compositor or recreate it here.
Lawn Framework's existing `lawn-clients` already contains Appearance,
TimeDate, UPower, PowerProfiles, NetworkManager, BlueZ and native audio.
Use the [framework clients](https://github.com/os-medusa/lawn-framework/tree/main/clients)
for eventual status/controls; test actual service integration separately
from the current peer fixtures. Missing service means unavailable, not 0%.
Panel owns presentation and emits semantic user actions, without privileged
or global keyboard grabs, direct hardware mutations or shell commands.

Use pinned Lawn Toolkit [AppearanceWatcher::follow](https://github.com/os-medusa/lawn-toolkit/blob/6e6d8d84eb244cd2f2b67abc627f556a378a10b1/src/ui/appearance.rs)
and [Theme](https://github.com/os-medusa/lawn-toolkit/blob/6e6d8d84eb244cd2f2b67abc627f556a378a10b1/src/ui/theme.rs);
reuse [Menu](https://github.com/os-medusa/lawn-toolkit/blob/6e6d8d84eb244cd2f2b67abc627f556a378a10b1/src/ui/menu.rs)
for rendering/interaction. Toolkit is private and not accessible by cloud Git
credentials, so this project's small GPUI platform-palette adapter and
ISO date/24h clock label are explicitly interim presentation, not a new
production theme, locale or menu toolkit. The existing compositor
[clock format](https://github.com/os-medusa/lawn-compositor/blob/153f2e020b1b45b7ee1b69b33e3b68c94419957a/src/shell/menubar/clock_format.rs)
uses ICU skeletons and optional seconds; make shared locale formatting
available via Toolkit instead of maintaining independent formatting.
Clock should refresh at minute boundaries by default and on TimeDate,
locale/timezone or resume notifications when services are connected.
Use one shared timer for multiple panels; no idle FPS or sub-minute polling.

Session launches each privileged shell component with distinct capabilities
bound to its actual Wayland connection, never UID, PID, namespace or
claimed app ID. Restrict menu/control/slot privileges independently, revoke
on disconnect, validate serials, clean up popup/role/output lifetimes, and
do not expose unrelated clients' windows or UI data.

Native production acceptance: client socket tests for layer geometry,
exclusive zones, output changes and protocol errors; two application/menu
fixture clients for focus change and stale actions; status item configure,
resize, input, popup, removal and security; workspace and appearance
batches; real compositor Wayland smoke, fullscreen/maximization, hotplug,
fractional scaling and battery-idle measurements. Disable the old in-process
panel when standalone ownership is activated; never run both authoritative
panels. No other repository is changed by this initial implementation.
