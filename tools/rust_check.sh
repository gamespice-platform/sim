#!/usr/bin/env bash
# The Rust checks (fmt, clippy, tests), then a release library in build/ when they pass.
#   tools/rust_check.sh [--fmt] [--no-test] [--lib] [--web-api] [crate...]
# --fmt formats the sources first; --no-test compiles the tests but runs none; --lib builds the library; crates limit the tests (default: all).
# On a build box: hv <worktree> local tools/rust_check.sh --lib. Then, here, with no build:
#   CARGO_TARGET_DIR=$PWD/build ci/install.sh --no-build
# --web-api also compiles the binding against the API the web build uses: the engine's own, dumped from $GODOT4_BIN (else
# $GODOT, else godot on PATH). Some signatures differ from the prebuilt API (`SceneTree.get_root` is no Option there), and
# only CI's web rows saw it. For this machine's target: no emscripten or nightly needed, and none of their errors shown.
# The build cache stays outside the checkout, so a job brings back only the sources and build/.
# One cache per worktree: cargo keys a workspace crate by its path inside the workspace, so two worktrees sharing a
# cache take each other's crates for fresh.
# The cache root is ~/gpu/cargo-target where that is on /mnt/gpufs (a build box's small system disk fills with
# them), else ~/.cache/gs-sim-target; a run also deletes the root's caches whose checkouts are all gone.
# GS_SIM_TARGET names one cache directory instead.
# cargo takes a source older than its last build for unchanged, and a job's copy keeps the mtimes of the tree it came
# from: after a rebase, or in the box's second workspace of the same worktree, the cache returned an old library. So
# each source gets the time this cache first saw its content, runs on one cache take turns, and --lib fails when a
# #[class] or #[func] of the sources is not in the library.
# gpu-offload: ok
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"
root="$HOME/.cache/gs-sim-target"
gpu=$(readlink -f "$HOME/gpu" || true)
if mountpoint -q /mnt/gpufs && [[ $gpu == /mnt/gpufs/* && -w $gpu ]]; then root="$HOME/gpu/cargo-target"; fi
export CARGO_TARGET_DIR="${GS_SIM_TARGET:-$root/$(basename "$PWD")}"
if [ -z "${GS_SIM_TARGET:-}" ]; then
    mkdir -p "$CARGO_TARGET_DIR"
    grep -qxF "$PWD" "$CARGO_TARGET_DIR/.checkouts" 2>/dev/null || echo "$PWD" >>"$CARGO_TARGET_DIR/.checkouts"
    # Only caches that list their checkouts: anything else under the root is someone's own and stays.
    for list in "$root"/*/.checkouts; do
        live=0
        while IFS= read -r co; do [ ! -e "$co/tools/rust_check.sh" ] || live=1; done <"$list"
        [ $live = 1 ] || { echo "rust_check: pruning ${list%/*}"; rm -rf -- "${list%/*}"; }
    done
fi
fmt=0; lib=0; test=1; web=0; crates=()
for a in "$@"; do
    case $a in
        --fmt) fmt=1 ;;
        --lib) lib=1 ;;
        --no-test) test=0 ;;
        --web-api) web=1 ;;
        -*) echo "rust_check: unknown option $a" >&2; exit 2 ;;
        *) crates+=(-p "$a") ;;
    esac
done
[ ${#crates[@]} -gt 0 ] || crates=(--workspace)
mkdir -p "$CARGO_TARGET_DIR"
exec 9>>"$CARGO_TARGET_DIR/.run.lock"
flock -n 9 || { echo "rust_check: waiting for another run on $CARGO_TARGET_DIR"; flock 9; }
cd rust
[ $fmt = 0 ] || cargo fmt
cargo fmt --check
# "<sha256> <first seen> <path>" per source. The list is replaced before the build: a run that dies leaves later times
# than any build, never earlier ones.
seen="$CARGO_TARGET_DIR/.sources"; now=$(date +%s.%N); declare -A was=()
if [ -f "$seen" ]; then while read -r sum at path; do was[$path]="$sum $at"; done <"$seen"; fi
while read -r sum path; do
    at=$now; old=${was[$path]:-}
    [ "${old% *}" != "$sum" ] || at=${old#* }
    touch -d "@$at" "$path"
    echo "$sum $at $path"
done < <(find . -path ./target -prune -o -type f -print0 | xargs -0 sha256sum) >"$seen.new"
mv "$seen.new" "$seen"
cargo clippy --locked -- -D warnings
if [ $test = 1 ]; then cargo test --locked "${crates[@]}"; else cargo check --locked --tests "${crates[@]}"; fi
if [ $web = 1 ]; then
    GODOT4_BIN="${GODOT4_BIN:-${GODOT:-$(command -v godot || true)}}"
    [ -x "$GODOT4_BIN" ] || { echo "rust_check: --web-api needs a Godot binary in GODOT4_BIN" >&2; exit 2; }
    export GODOT4_BIN
    echo "rust_check: the web API"
    # The threads form: the other one's lazy tables do not compile off wasm. Both read the same API.
    CARGO_TARGET_DIR="$CARGO_TARGET_DIR/web-api" cargo check --locked -p gs-sim-gdext --features web-threads
fi
if [ $lib = 1 ]; then
    cargo build --locked --release
    out="../build/$(rustc -vV | sed -n 's/^host: //p')/release"
    mkdir -p "$out"
    python3 ../tools/lib_names_check.py crates/gs-sim-gdext/src "$CARGO_TARGET_DIR"/release/lib*.so
    cp "$CARGO_TARGET_DIR"/release/lib*.so "$out/"
fi
echo "rust_check: ok"
