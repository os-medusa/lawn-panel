# Lawn Panel

A standalone Rust / GPUI Fast panel for Lawn and Medusa OS. This first slice
implements a genuine Wayland top-edge layer surface with a 32-logical-pixel
exclusive zone and no keyboard focus, plus an explicit ordinary-window
preview. It is not yet the full desktop menu bar.

- Local date and time, with clickable date visibility.
- Re-arms a single timer at the next wall-clock minute boundary; not a
  periodic paint/animation loop. No notification if the label did not change.
- Follow-system platform appearance, or explicit light/dark.
- The global menu, workspaces, tray and control-center modules are visibly
  unavailable until live adapters are connected. No fabricated system data.
- Single default-output surface for now. No fake xdg positioning, fallback
  to an ordinary window, global keyboard grabs or forced activation.

## Build and use

Install Rust 1.101, the GPUI Wayland native development dependencies, and
a Mesa/Vulkan runtime. Run on a Wayland session:

```sh
cargo build --locked
cargo run --locked -- --panel     # native role, also the default
cargo run --locked -- --preview   # explicit ordinary window
cargo run --locked -- --theme dark
cargo run --locked -- --theme light
cargo run --locked -- --clock
```

Native mode requires `zwlr_layer_shell_v1`. The current Lawn compositor
does not implement that role; see the source-pinned
[compositor contract](docs/compositor-contract.md). A compatible compositor
can host the panel independently of Lawn. Native Wayland surface creation
and graphics have not yet been smoke-tested in a live graphical session.
The cloud environment has no Wayland session.

The `--clock` CLI and non-GUI tests run headlessly:

```sh
cargo test --locked --no-default-features
cargo clippy --locked --no-default-features --all-targets -- -D warnings
cargo fmt --check
cargo check --locked --all-targets
```

The initial clock label is ISO date and 24-hour local time via Jiff;
shared Lawn locale, appearance watcher, menu widgets and Framework service
clients must replace these interim adapters when the pinned private
dependencies can be linked. Production wallpaper gradient, pure black
maximized backdrop, output lifecycle and task/status/menu integration are
explicitly compositor-owned requirements, not simulated in this panel.

MIT. No changes to Lawn Compositor, Toolkit, Framework, or Dock.
