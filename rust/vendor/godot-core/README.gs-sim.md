# godot-core 0.5.5, patched for GameSpice Sim

Upstream: https://github.com/godot-rust/gdext (crate `godot-core` 0.5.5, MPL-2.0; the license headers stay on every file).

Two changes, both in `src/obj/raw_gd.rs` (helpers in `src/classes/class_runtime.rs` and `src/lib.rs`, each marked `gs-sim patch`):

- `RawGd::check_rtti`, which runs on every engine call, cast, clone and conversion of a `Gd`, built the text of its panic message first: `ClassId::to_cow_str` under the global class-name lock. It now asks whether the object is alive and builds the text only when it is not. The check and the panic are unchanged. (Builds with the strict safeguards, i.e. debug, keep upstream's path.)
- `RawGd::is_dynamic_class_of::<Object>()` is true without asking the engine: every object is an `Object`. Upstream fetched the class name under the lock and called `Object::is_class` for every `Variant` read as `Gd<Object>`.

`CHECKS_AS_UPSTREAM` (`GSSimCell.set_checks_as_upstream(true)`) brings upstream's path back at run time: the fallback, and the A/B switch.

The rest is the published crate as is. Drop this directory and the `[patch.crates-io]` entry in `rust/Cargo.toml` once upstream ships the same, or when bumping godot-rust (re-apply the patch to the new version first).
