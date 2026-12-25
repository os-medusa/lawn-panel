# Lawn Panel

Independent Rust / GPUI Fast panel for Lawn and Medusa OS. The native mode
is a real Wayland layer-shell surface: top + left + right anchors, compositor
configured width, 32 logical-pixel exclusive zone, no keyboard focus.
An ordinary `--preview` window is explicitly separate.

## Implemented without the new compositor

- Local clock, clickable calendar (month navigation, day selection, Today),
  settings link and one minute-boundary timer. Date changes also follow
  the existing TimeDate client when the service is available.
- Follow-system appearance, explicit light/dark and shared Lawn Toolkit
  palette/icon theme. No fake wallpaper or maximized-window state.
- Pointer-only native anchored Control Center with real Framework clients:
  battery, current power profile and selection, NetworkManager connection
  status / Wi-Fi toggle / explicit scan / saved-network connect-disconnect,
  BlueZ status / on-off / paired-device connect-disconnect.
- Default PipeWire output volume/mute via the shared Framework AudioModel and event-loop readiness API. No connected-idle polling or second audio backend.
- Existing Cutefish Brightness service: actual per-connector values and
  +/- controls, owner/connector validation, per-display error reporting.
- Conventional KDE StatusNotifierItem watcher/host and D-BusMenu: live
  registration, icon pixmap or themed icon, activate/secondary/context
  actions, menu layout, leaf selection and owner loss. It does not steal an
  existing watcher. No periodic scan, no clipboard capture.
- Direct Settings module links for installed Cutefish Settings. Its absence
  is shown explicitly. New network credentials and pairing stay in Settings.

The native global menu, compositor-specific status surfaces and current
keyboard-layout indicator are not yet available to an external panel.
Audio output controls use the restored shared Framework readiness API; further audio routing and input management remain in Settings. No virtual desktop widget or placeholder; it is not a panel feature.

## Build

This private repo intentionally uses the user's existing **private**
Lawn Framework and Lawn Toolkit, pinned below. They are not bundled or
copied into tracked files. Install Rust 1.101, GPUI Wayland development
dependencies (Wayland, xkbcommon, fontconfig, freetype, Vulkan etc.), PipeWire/SPA development libraries and libclang, and a Mesa/Vulkan runtime. Configure normal Git authentication with read-only
access to both dependency repositories.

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

Native mode requires `zwlr_layer_shell_v1`. The current Lawn compositor
does not expose the role; see [compositor contract](docs/compositor-contract.md).
A different layer-shell compositor can host it. Both GUI modes connect the
same live service adapters; they never fabricate missing data. On a host
without the Cutefish service, brightness, appearance and Settings functions
report unavailable. Clicking an enabled control is what issues a request.
No actual graphical Wayland session, real PipeWire daemon or hardware, user's system bus/device mutations, or user's live tray session were tested in the cloud.

## Verification

```sh
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features desktop,tray,audio
cargo clippy --locked --all-targets -- -D warnings
cargo check --locked --all-targets
cargo fmt --check
# On a host allowing isolated Unix-domain socket listeners (no user bus):
cargo test --locked --no-default-features --features tray --test tray_private_bus -- --ignored
```

CI requires optional repository/org secret
`LAWN_DEPENDENCIES_READ_TOKEN` with read-only contents access to
`os-medusa/lawn-framework` and `os-medusa/lawn-toolkit`. When absent, the
workflow produces a visible warning and **skips integrated checks**, not a
claim of verified build. Local prepared snapshots were used for checks.

Source-pinned [service integration and limitations](docs/service-integration.md).

MIT. No other repo changed by this panel implementation.
