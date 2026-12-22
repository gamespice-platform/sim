#!/usr/bin/env bash
# The Rust checks (fmt, clippy, tests), then a release library in build/ when they pass.
#   tools/rust_check.sh [--fmt] [--lib] [crate...]
# --fmt formats the sources first; --lib builds the library; crates limit the tests (default: all).
# On a build box: hv <worktree> local tools/rust_check.sh --lib. Then, here, with no build:
#   CARGO_TARGET_DIR=$PWD/build ci/install.sh --no-build
# The build cache stays outside the checkout, so a job brings back only the sources and build/.
# One cache per worktree: cargo keys a workspace crate by its path inside the workspace, so two worktrees sharing a
# cache take each other's crates for fresh.
# gpu-offload: ok
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${GS_SIM_TARGET:-$HOME/.cache/gs-sim-target/$(basename "$PWD")}"
fmt=0; lib=0; crates=()
for a in "$@"; do
    case $a in
        --fmt) fmt=1 ;;
        --lib) lib=1 ;;
        -*) echo "rust_check: unknown option $a" >&2; exit 2 ;;
        *) crates+=(-p "$a") ;;
    esac
done
[ ${#crates[@]} -gt 0 ] || crates=(--workspace)
cd rust
[ $fmt = 0 ] || cargo fmt
cargo fmt --check
cargo clippy --locked -- -D warnings
cargo test --locked "${crates[@]}"
if [ $lib = 1 ]; then
    cargo build --locked --release
    out="../build/$(rustc -vV | sed -n 's/^host: //p')/release"
    mkdir -p "$out"
    cp "$CARGO_TARGET_DIR"/release/lib*.so "$out/"
fi
echo "rust_check: ok"
