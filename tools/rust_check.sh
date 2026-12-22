#!/usr/bin/env bash
# The Rust checks (fmt, clippy, tests), then a release library in build/ when they pass.
#   tools/rust_check.sh [--fmt] [--no-test] [--lib] [crate...]
# --fmt formats the sources first; --no-test compiles the tests but runs none; --lib builds the library; crates limit the tests (default: all).
# On a build box: hv <worktree> local tools/rust_check.sh --lib. Then, here, with no build:
#   CARGO_TARGET_DIR=$PWD/build ci/install.sh --no-build
# The build cache stays outside the checkout, so a job brings back only the sources and build/.
# One cache per worktree: cargo keys a workspace crate by its path inside the workspace, so two worktrees sharing a
# cache take each other's crates for fresh.
# The cache root is ~/gpu/cargo-target where that is on /mnt/gpufs (a build box's small system disk fills with
# them), else ~/.cache/gs-sim-target; a run also deletes the root's caches whose checkouts are all gone.
# GS_SIM_TARGET names one cache directory instead.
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
fmt=0; lib=0; test=1; crates=()
for a in "$@"; do
    case $a in
        --fmt) fmt=1 ;;
        --lib) lib=1 ;;
        --no-test) test=0 ;;
        -*) echo "rust_check: unknown option $a" >&2; exit 2 ;;
        *) crates+=(-p "$a") ;;
    esac
done
[ ${#crates[@]} -gt 0 ] || crates=(--workspace)
cd rust
[ $fmt = 0 ] || cargo fmt
cargo fmt --check
cargo clippy --locked -- -D warnings
if [ $test = 1 ]; then cargo test --locked "${crates[@]}"; else cargo check --locked --tests "${crates[@]}"; fi
if [ $lib = 1 ]; then
    cargo build --locked --release
    out="../build/$(rustc -vV | sed -n 's/^host: //p')/release"
    mkdir -p "$out"
    cp "$CARGO_TARGET_DIR"/release/lib*.so "$out/"
fi
echo "rust_check: ok"
