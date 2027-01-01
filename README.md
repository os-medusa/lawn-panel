# Lawn Panel

Independent Rust / GPUI Fast panel for Lawn and Medusa OS. The native mode
is a real Wayland layer-shell surface: top + left + right anchors, compositor
configured width, 32 logical-pixel exclusive zone, no keyboard focus.
An ordinary `--preview` window is explicitly separate.

## Cutefish MenuBar visual port

The standalone GPUI strip follows the source MenuBar in Cutefish Compositor
[`b9331fea`](https://github.com/os-medusa/cutefish-compositor/tree/b9331feaf41b332672d4f0d4302056552a5a8323):
32 logical pixels; 16px status artwork (22px battery), 12px entry padding,
10pt source text rounded by the original Label display-size rule (13 logical pixels),
selected/context plates, original light/dark SVGs, and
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
  MPRIS discovers actual session players, displays current track/playback,
  and sends capability-checked actions to the current verified unique owner.
- Real StatusNotifierItem and D-BusMenu owner: original icon preference,
  monochrome pixmap treatment, native pointer actions and actual menu data.
  No existing watcher is replaced.
- Settings links use the installed fixed executable and registered module
  names. Missing system services do not produce fictitious controls.

## Native supervised panel

The default native-protocols build binds the actual same GPUI-owned Wayland
connection after the first presented layer buffer. It consumes atomic
focused-application menu, current-output appearance and status-host snapshots.
Application leaf actions use a fresh native left-pointer press (no caller-
supplied serial); keyboard/touch menu activation is not fabricated. The
current output must be actually entered, unique and live; empty/revoked
snapshots close popups and withdraw private content and notifications.

- The source bar follows actual authorized fill/gradient, pure #000000
  maximized state, and a transparent or opaque panel layer without backdrop
  blur. Selection plates retain their color and geometry; separate popup
  glass effects remain unchanged.
- The default grouped Control Center and its simple detail popups send the
  original rounded single-body glass material through the existing compositor
  effect protocol on the actual GPUI-owned popup. The body is transparent
  only when that exact request is accepted locally; no client-side glass
  tint is drawn. Missing material/appearance authority, reduced transparency
  or unmatched configured geometry retains the opaque source fallback.
- Actual Lawn Keyboard1 settings owner supplies uppercase keyboard layout names;
  choose only a current advertised layout. The same source zero-icon gap is
  kept for the text entry. Real account/appearance owners provide settings
  controls including dark mode. D-BusMenu leaf actions are checked against
  the displayed unique-owner/path/revision/generation and a fresh GetLayout.
  DBusMenu's Event request cannot carry a revision, so this is observed
  stale-action rejection, not an atomic promise against a racing producer.
- The current compositor status-host consumer is strict two-phase: bind
  actual mapped role, receive metadata, then submit measured positive slot
  area only after a successful matching native presentation. Published Lawn
  compositor `ea549f9` does not yet produce metadata/configure producers
  before a positive area, so real status slots require the narrow server
  bootstrap compatibility fix; no artificial area is reserved here.
- The notification center acquires the standard service only on a live
  compositor-supervised active output; it never replaces another owner, does
  not persist notification bodies, and clears authority on revocation.
  Ordinary standalone preview retains the local calendar.

This stage does not claim full Cutefish parity. Recording and unavailable
session-power actions have no external authority yet; source privacy modules
without actual owners are not fabricated. The original custom Look,
frost/morph, separate Control Center modules, slider knob, and multi-card
notification backdrop glass still require additional material/geometry
integration. Generic menus retain the source menu palette. The popup effect
protocol has no compositor applied/presentation acknowledgement; native
physical glass rendering remains a separate integration qualification.
The real original C++ reference workflow has rendered the pinned source;
measured image/geometry comparison is separate from live Wayland/hardware
acceptance. See [compositor contract](docs/compositor-contract.md).

## Build

This repository follows the Lawn Framework and Lawn Toolkit `main` branches. They are not bundled or
copied into tracked files. Install Rust 1.101, GPUI Wayland development
dependencies (Wayland, xkbcommon, fontconfig, freetype, Vulkan etc.), PipeWire/SPA development libraries, libclang, ICU development libraries, and a Mesa/Vulkan runtime. Use normal Git authentication if needed for read-only access to the dependency repositories.

```sh
bash scripts/prepare-deps.sh
cargo generate-lockfile
cargo build --locked
cargo run --locked -- --panel
cargo run --locked -- --preview
cargo run --locked -- --theme system
cargo run --locked -- --theme dark
cargo run --locked -- --theme light
cargo run --locked -- --clock
```

The preparation script resolves Toolkit and Framework `refs/heads/main` once, checks out the exact detached commits, and verifies both Git identities. For a recorded build set `LAWN_PANEL_TOOLKIT_REV` and `LAWN_PANEL_FRAMEWORK_REV` to full commit SHAs. It substitutes only the Framework Toolkit sibling path. Cargo generates an ignored lock for each build; packaging preserves the exact generated lock. Native protocols also prepare the official GPUI Fast Linux 0.1.24 crate, authenticated by its
locked archive SHA-256, with the narrow audited patch under ignored `deps/`.
No Cargo cache or system GPUI installation is edited. See the native bridge
patch for exact lifecycle hooks.

Native mode requires `zwlr_layer_shell_v1`. See the [compositor contract](docs/compositor-contract.md). The [Toolkit popup host integration](docs/popup-toolkit-integration.md) preserves native roles and the source-specific popup geometry while sharing the Toolkit factory; it never substitutes an overlay or a second GPUI engine.
A different layer-shell compositor can host it. Both GUI modes connect the
same live service adapters; they never fabricate missing data. On a host
without the Cutefish service, brightness, appearance and Settings functions
report unavailable. Clicking an enabled control is what issues a request.
An isolated actual GPUI Panel subprocess has been exercised over an inherited
Wayland socket with the pinned headless compositor and its narrow status
bootstrap prerequisite: a real 1920×32 layer, measured producer slot, actual
focused menu popup and exactly one real-pointer leaf activation, followed by
seat withdrawal and re-admission. The released server's idle lease transport
retirement requires a separate narrow server compatibility fix. With both
prerequisites in an isolated exact source checkout, the current production
Panel passed all three actual shutdown modes, including cooperative normal
exit on lease EOF and terminal server shutdown without a signal. See the
[reproducible native fixture](ci/native-e2e/README.md). No hardware, user's
display, PipeWire daemon, system bus/device mutation or live tray session was used.

## Verification

The opt-in [visual capture harness](docs/visual-capture.md) draws the same
production strip using GPUI's real WGPU headless renderer, with deterministic
inputs. At 1x, 1.5x and 2x it passed 30 scenarios (39 real renders), including
physical checked-plate geometry, opaque light/dark, pure black maximized and
alpha-ramp inference from black/white captures (max 2/255 error). The independent original C++ reference workflow has now rendered the
exact source (run 51842470227). The comparison with the first stock Panel
artifact measured exact opaque/maximized center color, gradient alpha error
at most 2/255, and matching checked-plate dimensions; text advance and
rasterization still differ. The same production fixture also passed all
30 scenarios (39 renders) after the source silhouette shadow, keyboard gap
and Label pixel-size fixes. Compared against the actual original source
artifact, all 30 color/geometry checks pass; the checked plate x residual is
−1, −2, −2 physical pixels at 1×, 1.5×, 2× and the clock ink width matches at
all three scales. Rasterization and some placements still differ. The media
tile also passed 18 actual offscreen geometry/control renders. This is source-
contract qualification, not a claim of pixel-identical Wayland output.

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

Panel-owned code is MIT. Repetitive source-license headers are retained
verbatim with their source-path associations in [SOURCE-NOTICES.txt](SOURCE-NOTICES.txt);
original BSD-3-Clause notices are preserved in `LICENSES/`. Upstream
attribution identifies the referenced source material, not authorship of the
independent Rust implementation. Native artwork is preserved with its original notice
and applicable BSD-3-Clause / Paper CC BY-SA 4.0 license in `assets/cutefish/`.
Distributors must include these notices and license files.
