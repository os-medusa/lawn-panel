# Service integration and scoped native owner

Pinned inputs, prepared under ignored deps/:

* [Lawn Framework 874c104ccbfc2cdab816f8f2e1f47320b2c952ab](https://github.com/os-medusa/lawn-framework/tree/874c104ccbfc2cdab816f8f2e1f47320b2c952ab)
* [Lawn Toolkit 2fb00135b617438773b1311426ea1bd83b1b1967](https://github.com/os-medusa/lawn-toolkit/tree/2fb00135b617438773b1311426ea1bd83b1b1967),
  shared popup-host/Scroller and component candidate. The Framework source originally pins
  05facb22b33c24c1bb4f5f166d25b420b448a989; preparation verifies that exact original declaration before
  substituting the common reviewed sibling Toolkit path. Historical source
  links below describe the original service API integration.
* GPUI Fast 0.1.24.

The desktop service worker owns one existing Lawn EventLoop, its local
Framework Rc objects and retained signals. The UI receives one coalesced
latest-state snapshot via an async channel. UI actions post to the event
loop, never mutate models off their owner thread. No recurring polling of
service properties, scan timers, application repaint timers or second
general-purpose service library. The independent standard SNI protocol
adapter uses the same zbus 5 transport implementation as Toolkit;
its watcher/host is not another system service client.

| Capability | Shared API / wire | Implemented now |
|---|---|---|
| Battery | [UPower Device](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/upower/device.rs), existing DisplayDevice | Ready/present/percentage validation, actual charge state if supplied, owner loss/rebind, no 0% sentinel |
| Power | [PowerProfiles](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/powerprofiles/mod.rs) | Actual profile list/degraded status and selection. Shared getter/model retained. Existing setter is optimistic and does not expose method errors, so validated selection uses the same Toolkit Proxy to await original ActiveProfile property acknowledgment; shared model signal provides authoritative display. |
| Network | [Monitor](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/networkmanager/monitor.rs), [Model](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/networkmanager/model.rs) | Owner-scoped active display, Wi-Fi state, explicit scan, existing saved connections connect/disconnect, unavailable/error shown, no password handling. New networks are handled by Settings. |
| Bluetooth | [Manager](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/bluez/mod.rs) | Existing adapter state, paired devices, connected names, enable/disable, paired connect/disconnect, failures from Framework signals. New pairing stays in Settings. |
| Brightness | Existing [Settings Brightness client](https://github.com/os-medusa/settings/blob/ec2db23e1c5841f14ad02232e7738c14096ced80/src/pages/display/displaypage.cpp) | Owner-pinned separate service name, exact displays / displayBrightness / setDisplayBrightness and topology/value-change signal names. Per-display actual values, partial errors, actual source level track with owner/connector validation. No new DDC/sysfs or driver logic. |
| Appearance | [Appearance client](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/appearance/mod.rs), [Toolkit Theme](https://github.com/os-medusa/lawn-toolkit/blob/05facb22b33c24c1bb4f5f166d25b420b448a989/src/ui/theme.rs), [ThemeIcon](https://github.com/os-medusa/lawn-toolkit/blob/05facb22b33c24c1bb4f5f166d25b420b448a989/src/ui/icon.rs) | Actual dark, reduced transparency, font family and icon theme; validated unique current owner dark-mode request using the original Framework wire, no optimistic state. The actual compositor separately owns per-output bar/backdrop contrast. |
| Time | [TimeDate](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/timedate/mod.rs) | Actual service timezone where available, original ICU regional clock pattern and configured date/seconds options, aligned minute or explicitly enabled second timer. Source NotificationCenter on active supervised native Panel, local calendar only as ordinary fallback. |
| Sound | [Framework native Audio](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/audio/native.rs) | Default output name, volume and mute, writable capability, real Framework AudioModel, volume steps and mute/unmute. Backend readiness_fd is registered with the same Toolkit EventLoop and dispatch(Duration::ZERO) occurs on readiness; Session::retry_at provides a one-shot disconnected retry. Generation + object.serial checks prevent acting on replaced sinks; no optimistic status, no connected-idle polling. The Settings link covers advanced routing/input. |
| Media | Standard `org.mpris.MediaPlayer2` / `org.mpris.MediaPlayer2.Player` | Existing Toolkit session transport, event-driven discovery and properties, source sticky playing-player selection, actual track/artist/identity and playback capability. The displayed unique owner and generation, current well-known-name owner and fresh capabilities are revalidated before Previous/Play/Pause/Next; no arbitrary player activation, URL/artwork retrieval or idle polling. Unknown or unreadable data is not fabricated as Not Playing. |
| Tray | Standard org.kde.StatusNotifierItem, org.kde.StatusNotifierWatcher, com.canonical.dbusmenu | Existing watcher preserved; host registrations and owner-scoped item identity, properties/signals, ARGB → RGBA pixmap, Toolkit themed icon fallback, root AboutToShow/GetLayout, leaf Event clicked, activate/secondary/context. Menu rows respect visibility/enabled/check/separator, nested layout shown indented. Lazy submenu updates, keyboard navigation, tooltips/overlays and XEmbed are not asserted. Wayland provides no global coordinates, so the fallback SNI activation position hint is neutral (0,0); DBusMenu popup anchors to actual panel-local input. |
| Settings | [Settings CLI](https://github.com/os-medusa/settings/blob/ec2db23e1c5841f14ad02232e7738c14096ced80/src/main.cpp) | Fixed executable /usr/bin/cutefish-settings and exact registered pages sound, wlan, ethernet, bluetooth, battery, power, display, keyboard, datetime, appearance; no shell or interpolated arbitrary command. Missing binary marked unavailable. New Lawn Settings not asserted. |

The original global menu and custom app-drawn Wayland status-item protocol
remain where source authority lives, see compositor contract. This panel
does not need compositor changes for the conventional SNI/D-BusMenu host.
Virtual desktops are intentionally not a panel feature.

Popup controller uses GPUI's parent-anchored native xdg_popup support from
layer-shell, no grab and no keyboard focus request. Calendar, controls and
tray menus share the controller and dismiss competing popups. Pointer-only
toggle/Close/parent destruction are implemented; automatic outside-click
dismissal and keyboard navigation are not promised. No oversized bar,
fake desktop positions or global keyboard grabs.

Tests: local headless model and CLI checks, actual in-memory D-Bus peer
item GetAll, activation, menu layout/event and brightness wire fixtures.
Additional isolated dbus-daemon watcher/host, notification and MPRIS routing tests require
private Unix-domain socket listeners; cloud sandbox blocks bind, so they are
required tests run on a normal CI Linux host (the two tray-only tests are explicitly invoked there). The Framework readiness API itself was verified separately by 13 native
tests and borrowed-descriptor compile-fail lifetime test, using the exact
pinned commit. Panel audio model projection and stale identity checks use
synthetic Framework AudioObject fixtures; the disconnected no-bus fixture
explicitly disables real audio connection. The private PipeWire daemon
fixture is blocked by sandbox Unix socket policy, so actual hardware session
and control execution are not asserted. No real host bus settings mutations,
audio control, Bluetooth pairing or Settings launch performed by these tests.


## Native external integrations

- Keyboard layout: Lawn compositor `ru.medusium.lawn.Keyboard1`,
  `/ru/medusium/lawn/Keyboard`, properties `layout` and `layouts`, existing
  no-arg change signals. The UI only exposes configured IDs when more than
  one exists, and revalidates the unique current service owner and fresh
  advertised membership before `setLayout(s)->b`. No global keyboard grab,
  user login settings or arbitrary layout-list writes. The matching Lawn
  compositor is required; an older compositor is reported as unavailable.
- Tray: actual DBusMenu revision and local generation, exact item owner and
  menu pathname, real `AboutToShow` for reachable submenu on native hover,
  fresh item/layout query before leaf Event, and generation-scoped close
  on popup retirement. A producer's wire Event lacks a revision argument,
  so this rejects observed staleness but cannot make remote updates atomic.
- Notifications: standard `org.freedesktop.Notifications` owner with no name
  replacement, in-memory history only, actual generation/epoch checked at
  signal admission and fresh snapshot delivery. Parent release and secure
  transitions clear authority synchronously. A transport emission admitted
  before revocation can complete; no old-epoch emission begins afterward.
  App icon is a validated theme name only; no raw image/file/URL fetching.
- Global menu and bar appearance: see the exact
  [native compositor contract](compositor-contract.md).

The material follow-up locally passed 67 default-feature tests (48 library,
17 GUI/model, 2 CLI), 19 no-default tests, strict Clippy in both configurations,
and the real 30-scenario/39-render software WGPU suite. Exact popup wire and
transport EOF tests, MPRIS real peer/model and source media geometry passed.
The three real private-broker fixtures could not start in the restricted
cloud because named UNIX-domain socket creation was denied; they remain
required hosted tests, as do the two explicitly isolated tray tests. No
fallback or mock is substituted. See the compositor contract for the actual
supervised subprocess results and separate physical-output qualification.
