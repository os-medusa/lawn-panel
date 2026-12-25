# Lawn Panel

Independent Rust / GPUI Fast panel for Lawn and Medusa OS. The native mode
is a real Wayland layer-shell surface: top + left + right anchors, compositor
configured width, 32 logical-pixel exclusive zone, no keyboard focus.
An ordinary `--preview` window is explicitly separate.

## Cutefish MenuBar visual port

The standalone GPUI strip follows the source MenuBar in Cutefish Compositor
[`b9331fea`](https://github.com/os-medusa/cutefish-compositor/tree/b9331feaf41b332672d4f0d4302056552a5a8323):
32 logical pixels; 16px status artwork (22px battery), 12px entry padding,
10pt source text, selected/context plates, original light/dark SVGs, and
source status ordering. Its clock uses ICU skeletons and the same
regional/date/seconds preferences, with a minute- or second-aligned timer.
The account badge uses the actual local account and AccountsService picture.
Services are not represented by text diagnostics or fabricated status icons.

- The opaque source accessibility fallback is #202020 or #DADADA when no
  authoritative native compositor appearance is attached. The shared strip
  defines native gradient and pure-black maximized behavior; stock GPUI alone
  cannot infer wallpaper, maximization, or grant a native status host.
- Actual Control Center / individual Wi-Fi, Ethernet, Bluetooth, Sound and
  Battery pages use the source popup, tile, row, switch, and level geometry.
  Native Framework owners receive existing validated commands. Brightness
  is per-connector and audio controls use the current PipeWire output.
- Real StatusNotifierItem and D-BusMenu owner: original icon preference,
  monochrome pixmap treatment, native pointer actions and actual menu data.
  No existing watcher is replaced.
- Settings links use the installed fixed executable and registered module
  names. Missing system services do not produce fictitious controls.

This is a first visual parity stage, not a claim of full source behavior.
The native compositor has real appearance, global-menu and status-host
contracts; the stock GPUI client does not yet bind those contracts. The
keyboard layout and native status surfaces therefore stay absent, rather
than appearing as placeholders. The existing calendar is retained until the
actual NotificationCenter owner is integrated. The source control center
media, privacy, inactive-user, dark-theme setter, customized glass and
additional device-routing features are not fabricated. No hardware or live
user bus has been tested here.

## Build

This repository uses the existing Lawn Framework and Lawn Toolkit, pinned below. They are not bundled or
copied into tracked files. Install Rust 1.101, GPUI Wayland development
dependencies (Wayland, xkbcommon, fontconfig, freetype, Vulkan etc.), PipeWire/SPA development libraries, libclang, ICU development libraries, and a Mesa/Vulkan runtime. Use normal Git authentication if needed for read-only access to the dependency repositories.

```sh
bash scripts/prepare-deps.sh
cargo build --locked
cargo run --locked -- --panel
cargo run --locked -- --preview
cargo run --locked -- --theme system
cargo run --locked -- --theme dark
cargo run --locked -- --theme light
cargo run --locked -- --clock
```

The preparation script verifies both exact Git commit IDs; its only
disposable manifest substitution is the already-pinned Framework Toolkit
git dependency to the sibling checkout under ignored `deps/`.

Native mode requires `zwlr_layer_shell_v1`. See the [compositor contract](docs/compositor-contract.md).
A different layer-shell compositor can host it. Both GUI modes connect the
same live service adapters; they never fabricate missing data. On a host
without the Cutefish service, brightness, appearance and Settings functions
report unavailable. Clicking an enabled control is what issues a request.
No actual graphical Wayland session, real PipeWire daemon or hardware, user's system bus/device mutations, or user's live tray session were tested in the cloud.

## Verification

The opt-in [visual capture harness](docs/visual-capture.md) draws the same
production strip using GPUI's real WGPU headless renderer, with deterministic
inputs. At 1x, 1.5x and 2x it passed 30 scenarios (39 real renders), including
physical checked-plate geometry, opaque light/dark, pure black maximized and
alpha-ramp inference from black/white captures (max 2/255 error). No original
C++ executable screenshot was rendered in this run: the reference exporter
is included for a future source-to-port comparison. This is source-contract
qualification, not a claim of pixel-identical Wayland output.

```sh
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features desktop,tray,audio
cargo clippy --locked --all-targets -- -D warnings
cargo check --locked --all-targets
cargo fmt --check
# On a host allowing isolated Unix-domain socket listeners (no user bus):
cargo test --locked --no-default-features --features tray --test tray_private_bus -- --ignored
```

CI checks out both exact dependencies by commit, checks formatting, headless
and GUI targets, runs private-bus tray tests and uploads actual visual captures.
The local qualification used verified exact dependency snapshots.
 
Source-pinned [service integration and limitations](docs/service-integration.md).

Panel-owned code is MIT; source-adapted files retain their BSD-3-Clause
notices in `LICENSES/`. Native artwork is preserved with its original notice
and applicable BSD-3-Clause / Paper CC BY-SA 4.0 license in `assets/cutefish/`.
Distributors must include these notices and license files.
