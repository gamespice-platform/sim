# godot-core 0.5.5, patched for GameSpice Sim

Upstream: https://github.com/godot-rust/gdext (crate `godot-core` 0.5.5, MPL-2.0; the license headers stay on every file).

Eight changes. The eighth (`src/builtin/`: vectors, basis, transform2d, quaternion) makes the math methods answer as the engine does on a zero vector, a zero determinant or an unnormalised input, where upstream panics. The first two are in `src/obj/raw_gd.rs` (helpers in `src/classes/class_runtime.rs` and `src/lib.rs`, each marked `gs-sim patch`), the third in `src/meta/class_id.rs`, the fourth in `src/builtin/collections/`, the fifth in `src/builtin/variant/mod.rs`:

- `RawGd::check_rtti`, which runs on every engine call, cast, clone and conversion of a `Gd`, built the text of its panic message first: `ClassId::to_cow_str` under the global class-name lock. It now asks whether the object is alive and builds the text only when it is not. The check and the panic are unchanged. (Builds with the strict safeguards, i.e. debug, keep upstream's path.)
- `RawGd::is_dynamic_class_of::<Object>()` is true without asking the engine: every object is an `Object`. Upstream fetched the class name under the lock and called `Object::is_class` for every `Variant` read as `Gd<Object>`.
- An engine class whose name a typed array's element type registered first (`ClassId::new_dynamic`) takes that entry on its own first use. Upstream asserts it is the first, so `Array[AudioStream]` read before `AudioStream` was used made every later call that touched the class fail.
- `VarDictionary` and `VarArray` take a typed `Dictionary[K, V]` or `Array[T]`, as GDScript's untyped `Dictionary` and `Array` do: the same container, not a copy. Upstream panics in `to()`, aborts on a `#[func]` parameter and answers a default through `try_to().unwrap_or_default()`. A write through such a handle goes through the engine's `set`, which keeps the container's types. A typed Rust `Dictionary<K, V>` or `Array<T>` is checked as before.
- `Variant::to::<T>()` converts as a GDScript assignment to a typed variable does (int to float, String to StringName, Array to a packed array) where upstream panics. `try_to` stays strict, so it still tells one type from another.
- A packed array read from a variant that holds another packed array type is an error (`src/builtin/collections/packed_array.rs`). Upstream converted it and made up the values, so a `try_to` chain that tells the types apart took the first branch.
- After the Scene level is deinitialized (`ENGINE_GONE`), dropping a `Gd`, `Variant` or builtin value leaks it. Caches in `thread_local!` are destroyed by libc during `exit()`, after the engine is gone, and releasing a `Gd<Script>` there segfaulted every headless run that had filled one (`src/init/mod.rs`, `src/lib.rs`).

`CHECKS_AS_UPSTREAM` (`GSSimCell.set_checks_as_upstream(true)`) brings upstream's path back at run time: the fallback, and the A/B switch.

The rest is the published crate as is. Drop this directory and the `[patch.crates-io]` entry in `rust/Cargo.toml` once upstream ships the same, or when bumping godot-rust (re-apply the patch to the new version first).
