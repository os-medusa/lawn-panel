# Service integration (independent of compositor)

Private inputs, prepared under ignored deps/:

* [Lawn Framework 874c104ccbfc2cdab816f8f2e1f47320b2c952ab](https://github.com/os-medusa/lawn-framework/tree/874c104ccbfc2cdab816f8f2e1f47320b2c952ab)
* [Lawn Toolkit 05facb22b33c24c1bb4f5f166d25b420b448a989](https://github.com/os-medusa/lawn-toolkit/tree/05facb22b33c24c1bb4f5f166d25b420b448a989),
  the exact Toolkit revision already pinned by this Framework workspace.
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
| Brightness | Existing [Settings Brightness client](https://github.com/os-medusa/settings/blob/ec2db23e1c5841f14ad02232e7738c14096ced80/src/pages/display/displaypage.cpp) | Owner-pinned separate service name, exact displays / displayBrightness / setDisplayBrightness and topology/value-change signal names. Per-display actual values, partial errors, explicit +/- writes. No new DDC/sysfs or driver logic. |
| Appearance | [Appearance client](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/appearance/mod.rs), [Toolkit Theme](https://github.com/os-medusa/lawn-toolkit/blob/05facb22b33c24c1bb4f5f166d25b420b448a989/src/ui/theme.rs), [ThemeIcon](https://github.com/os-medusa/lawn-toolkit/blob/05facb22b33c24c1bb4f5f166d25b420b448a989/src/ui/icon.rs) | Actual dark state and icon theme where available, platform appearance fallback, shared palette and themed tray icons. Full typography/locale settings and compositor backdrop are separate. |
| Time | [TimeDate](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/timedate/mod.rs) | Local date/clock, actual service timezone if available, minute-boundary timer, popup calendar. No seconds loop. |
| Sound | [Framework native Audio](https://github.com/os-medusa/lawn-framework/blob/874c104ccbfc2cdab816f8f2e1f47320b2c952ab/clients/audio/native.rs) | Default output name, volume and mute, writable capability, real Framework AudioModel, volume steps and mute/unmute. Backend readiness_fd is registered with the same Toolkit EventLoop and dispatch(Duration::ZERO) occurs on readiness; Session::retry_at provides a one-shot disconnected retry. Generation + object.serial checks prevent acting on replaced sinks; no optimistic status, no connected-idle polling. The Settings link covers advanced routing/input. |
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
Two additional isolated dbus-daemon watcher/host routing tests require
private Unix-domain socket listeners; cloud sandbox blocks bind, so they are
explicit ignored tests run on a normal CI Linux host. The Framework readiness API itself was verified separately by 13 native
tests and borrowed-descriptor compile-fail lifetime test, using the exact
pinned commit. Panel audio model projection and stale identity checks use
synthetic Framework AudioObject fixtures; the disconnected no-bus fixture
explicitly disables real audio connection. The private PipeWire daemon
fixture is blocked by sandbox Unix socket policy, so actual hardware session
and control execution are not asserted. No real host bus settings mutations,
audio control, Bluetooth pairing or Settings launch performed by these tests.
