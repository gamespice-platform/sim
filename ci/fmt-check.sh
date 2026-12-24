#!/bin/bash
# rustfmt --check of the Rust workspace, exactly as CI's fmt step runs it. Formats nothing and compiles nothing.
#   ci/fmt-check.sh            this checkout, as it is on disk
#   ci/fmt-check.sh COMMIT     that commit's tree, whatever is checked out (ci/pre-push)
# Exit 0 formatted, 1 not, 3 no rustfmt on this machine.
set -euo pipefail
for d in "${CARGO_HOME:-$HOME/.cargo}/bin" /home/gamedev/.cargo/bin; do
    command -v cargo-fmt >/dev/null && break
    [ -x "$d/cargo-fmt" ] || continue
    PATH="$d:$PATH"
    # rustup's shims look for their toolchains under the caller's home, not next to themselves.
    [ ! -d "${d%/.cargo/bin}/.rustup" ] || export RUSTUP_HOME="${d%/.cargo/bin}/.rustup"
done
command -v cargo-fmt >/dev/null || { echo "fmt-check: no cargo-fmt on this machine" >&2; exit 3; }
tree="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." && pwd)"
if [ $# -gt 0 ]; then
    tree="$(mktemp -d)"; trap 'rm -rf -- "$tree"' EXIT
    git archive "$1" -- rust | tar -x -C "$tree"
fi
bad="$(cargo-fmt fmt --all --manifest-path "$tree/rust/Cargo.toml" --check -- -l)" && exit 0
# Nothing listed: it did not get as far as comparing (a file that does not parse, no toolchain); its own error is above.
[ -n "$bad" ] || { echo "fmt-check: rustfmt did not run to the end" >&2; exit 1; }
printf '%s\n' "$bad" | sort -u | sed "s|^$tree/|  |" >&2
echo "fmt-check: not formatted. Fix: hv <worktree> local tools/rust_check.sh --fmt (or cargo fmt in rust/), then commit." >&2
exit 1
