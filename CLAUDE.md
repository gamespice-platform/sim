# GameSpice Sim

**The native code behind the hot paths**, one required GDExtension (Rust, godot-rust `godot` 0.5.5), one module per job: bots (gs-bot's sight scan), snapshot (gs-net's snapshot encode and decode), interp (gs-net's per-frame interpolator draw), motor (gs-player-controller's collision queries and whole motor tick, `GSSimFpsBody`), panes (gs-props' pane impact sweep, `GSSimPaneSweep`). New hot code is Rust only. Where an older script original still exists, it is the specification the native code is held to until it is removed.

Read the family [CLAUDE.md](../../CLAUDE.md) first; this file is only what is specific to gs-sim. The reasoning is in [docs/design.md](docs/design.md), the browser build and its status in [docs/web.md](docs/web.md).

## Rules that bite

- **Bit-identical, not close.** A native kernel gives the script's exact answer: f32 vector math in the engine's order, f64 where the script computes in floats, one rounding to f32 where the script stores into a packed float array. The suite compares to the bit. [design](docs/design.md#precision)
- **The library is required.** Callers still reach a native class only through `ClassDB` by name (`GSSim.has`, `ClassDB.instantiate`), never as a typed class, so scripts parse before it is built. Add no new GDScript fallback.
- **Never commit a built library or the `.gdextension`.** Both are gitignored and written by `ci/install.sh`; a checkout without them is not a working install.
- **Plain web exports never carry the extension.** With the plain template, the `.gdextension` alone stops the game's scripts. Only a dlink nothreads export may carry it (the `web-wasm32` release zip, built by `ci/web.sh`). [web](docs/web.md)
- **Pure crates hold the logic.** Engine types only in `gs-sim-gdext`; kernels take plain arrays so `cargo test` covers them.
- **The snapshot wire format is frozen by the script codec.** Native encode and decode produce the same bytes; golden-byte tests guard it.

## Running and testing

- `cargo clippy --manifest-path rust/Cargo.toml --locked -- -D warnings`, `cargo fmt --check` and `cargo test`; `ci/install.sh` builds and installs the host library; `ci/check.sh` checks the matrix ([native-ci.md](docs/native-ci.md)). On a shared build machine, through its build queue.
- Link `addons/gs_core` and `addons/gs_bot` from their repos, install a library, import once, then `timeout 300 godot --headless --path . res://examples/sim_selftest.tscn`.
- A change to a module's script original in another repo is not done until this suite passes with the library installed.
