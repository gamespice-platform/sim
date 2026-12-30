<p align="right"><a href="../README.md">← Back to README</a></p>

# Native build, CI and release

**For**: whoever changes the Rust crate or cuts a GameSpice Sim release. The library is optional: every native function has a GDScript twin, and a web client runs them unless it was exported with the dlink template ([web](web.md)).

## Layout

| Path | What |
| --- | --- |
| `rust/` | the Cargo workspace (`rust/Cargo.toml`); `crates/gs-sim-gdext` builds the one `cdylib` (`gs_sim`), the other crates are plain Rust ([design](design.md)); every job skips with a notice while `rust/Cargo.toml` is absent |
| `ci/targets.tsv` | the platform matrix: platform, rust target, runner, library file, Godot feature key. The `web-wasm32` row is the dlink side module: `ci/web.sh` builds it (pinned nightly, emsdk), `ci/install.sh` only lays it out (`--no-build`) |
| `ci/install.sh` | build one platform and lay it out under `addons/gs_sim/bin/<platform>/`, then regenerate `addons/gs_sim/gs_sim.gdextension` (both gitignored) |
| `ci/package.sh` | zip one platform into `dist/gs_sim-<version>-<platform>.zip`, append `SHA256SUMS`, merge `natives.json` |
| `ci/check.sh` | offline: scripts parse, `targets.tsv` is whole, both workflows' matrices name every platform, and the Rust is formatted where rustfmt is installed. Compiles nothing |
| `ci/fmt-check.sh`, `ci/pre-push` | CI's `cargo fmt --check` on the checkout or on one commit; the hook refuses an unformatted push to main. Link it once per clone: `ln -s ../../ci/pre-push .git/hooks/pre-push` |

## Workflows

- `ci.yml`: gs-ci `validate` (GDScript), `ci/check.sh`, then a native job per platform: fmt and clippy (linux-x86_64 only), `cargo test`, `ci/install.sh`, the library uploaded as an artifact. Linux x86_64 and arm64, Windows x86_64, macOS arm64 and x86_64, Android arm64 and x86_64 (emulators), iOS arm64 (devices; the simulator has no library and runs GDScript). The phone rows are cross-builds, so they skip `cargo test`. Job `macos-universal` then joins the two Apple libraries those rows built into one dylib (`ci/install.sh --no-build` with `llvm-lipo`, on Linux, about a minute); it must not compile them again, which took 25 to 40 minutes on one macOS runner. Job `web` builds the side module with `ci/web.sh` (nightly-2026-01-10 with `rust-src`, emsdk 3.1.74, Godot for the API dump) and uploads it.
- `release.yml` (tag `v*`): validate, gs-ci's addon release (the GDScript zip), the native matrix, job `macos-universal` as in `ci.yml`, job `web` packs `web-wasm32` the same way, then `attach` uploads `gs_sim-<version>-<platform>.zip`, `natives.json` and `SHA256SUMS.natives` to the same GitHub release, verifying the sums first.

## How it reaches the CDN

It does not go from here. The site publishes an addon's pack from its release (hourly, or "Pull now") and holds the signing key, so this repository signs and uploads nothing to the content origin ([releases](../../gs-server-deploy/docs/releases.md)). A GDExtension must be a real file on disk, so the natives are never inside the mounted pack: the server install and the native client export unpack `gs_sim-<version>-<platform>.zip` at the project root, selecting by `natives.json`. The `.gdextension` lists only the platforms present, so a missing one means GDScript on that machine, never a load error.

## Phones

Android libraries link against API 24 with 16 KB pages. Godot's exporter puts the `.so` for each enabled architecture into the APK; no Gradle build is needed. iOS ships a bare dylib (install name `@rpath/libgs_sim.dylib`), which the exporter embeds in the app; an export needs a Mac and an Apple developer team id.

## Local

```bash
bash ci/check.sh                               # no build
heavy -- bash ci/install.sh                    # builds for this machine (cargo; the build is heavy)
bash ci/package.sh --version 0.1.0 --platform linux-x86_64
ANDROID_NDK_HOME=/path/to/ndk heavy -- bash ci/install.sh --platform android-arm64   # needs the rust target
heavy -- bash ci/web.sh                        # web side module (emsdk activated, GODOT4_BIN set)
bash ci/package.sh --version 0.1.0 --platform web-wasm32
```

Build on a box with a Rust toolchain (the build machine has stable Rust; run cargo through its build queue).
