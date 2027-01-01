<p align="right"><a href="../README.md">← Back to README</a></p>

## Adding to it

1. Anything that runs per tick, frame, player, bot or shot is written in Rust from the start. Do not add a GDScript version of it, and do not call between Rust and GDScript once per item: gather the input, compute and write back in Rust.
2. Put the logic in a crate under `rust/crates/` with no engine types, so `cargo test` covers it. Engine types belong only in `gs-sim-gdext`, the one crate that builds the library.
3. Start every `#[func]` in `gs-sim-gdext` with `crate::calls::hit("Class.method")`. `python3 tools/native_calls.py --fix` adds the missing ones.
4. Add the module to `GSSim.MODULES` in [`gs_sim.gd`](../addons/gs_sim/gs_sim.gd) and a row to the table in [design.md](design.md).
5. Raise `LEVEL` in [`gs_sim_api.gd`](../addons/gs_sim/gs_sim_api.gd) and add its line to [api-levels.md](api-levels.md).
6. In the calling addon, reach the class through `ClassDB` by name. A game that needs to override a native rule uses GameSpice Core's `GSNativeHooks`.
7. Release gs-sim before the addon or game release that calls the new code.

When you move an existing script path into Rust, the native code must give the script's answer to the bit ([precision](design.md#precision)), and the old script path is removed.

## Testing

| Check | Command |
| --- | --- |
| Rust tests | `cargo test --manifest-path rust/Cargo.toml --locked` |
| Lints and format | `cargo clippy --manifest-path rust/Cargo.toml --locked -- -D warnings` and `cargo fmt --manifest-path rust/Cargo.toml --check` |
| Workflow matrices, call counting, format (compiles nothing) | `bash ci/check.sh` |
| Engine suite | `GS_SIM_REQUIRE_NATIVE=1 timeout 300 godot --headless --path . res://examples/sim_selftest.tscn` |
| Weapon suite | `GS_SIM_REQUIRE_NATIVE=1 timeout 300 godot --headless --path . res://examples/sim_weapon_selftest.tscn` |

Before the engine suites, link the addons named in [`.gitignore`](../.gitignore) (gs-bootstrap does this with `./bootstrap.sh --only gs-sim`), build with `ci/install.sh` and import once. `GS_SIM_REQUIRE_NATIVE=1` makes a missing library a failure. CI runs both suites with it.

Link the push hook once per clone: `ln -s ../../ci/pre-push .git/hooks/pre-push`. It refuses a push to main with conflict markers or unformatted Rust.
