#!/bin/bash
# Offline checks for the build matrix and, where rustfmt is installed, the Rust formatting. Compiles nothing.
#   ci/check.sh
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; cd "$ROOT"
fail=0; bad() { echo "check: $*" >&2; fail=1; }
for f in ci/*.sh ci/pre-push; do bash -n "$f" || bad "$f does not parse"; done
awk -F'\t' '$0!~/^#/ && NF!=5 {exit 1}' ci/targets.tsv || bad "targets.tsv: every row needs 5 tab-separated columns"
dups="$(awk -F'\t' '$0!~/^#/{print $1}' ci/targets.tsv | sort | uniq -d)"
[ -z "$dups" ] || bad "targets.tsv: duplicate platform $dups"
# The web rows are the dlink side modules, single-threaded and pthread, and ci/web.sh builds them (docs/web.md).
# The threaded file needs its own base name: the engine dlopens a side module by base name.
[ "$(awk -F'\t' '$0!~/^#/ && $1 ~ /^web/' ci/targets.tsv)" = "$(printf 'web-wasm32\twasm32-unknown-emscripten\tubuntu-22.04\t{crate}.wasm\tweb.wasm32\nweb-wasm32-threads\twasm32-unknown-emscripten\tubuntu-22.04\t{crate}.threads.wasm\tweb.threads.wasm32')" ] ||
    bad "targets.tsv: the web rows must be web-wasm32 ({crate}.wasm, web.wasm32) and web-wasm32-threads ({crate}.threads.wasm, web.threads.wasm32)"
# Without it the threaded web module panics on the first call from a worker ("different thread than main").
grep -q '^web-threads = .*"godot/experimental-threads"' rust/crates/gs-sim-gdext/Cargo.toml && grep -q -- '--features web-threads ' ci/web.sh ||
    bad "the threaded web build must use the web-threads feature (godot/experimental-threads)"
grep -q 'emscripten-wasm-eh=false' rust/.cargo/config.toml 2>/dev/null || bad "rust/.cargo/config.toml lost the side-module flags"
for wf in .github/workflows/ci.yml .github/workflows/release.yml; do
    for p in $(awk -F'\t' '$0!~/^#/{print $1}' ci/targets.tsv); do
        grep -q "platform: $p\$" "$wf" || bad "$wf: matrix has no row for $p"
    done
done
bash ci/conflict-check.sh || bad "conflict markers in tracked files"
python3 tools/native_calls.py --check || bad "a #[func] without crate::calls::hit (tools/native_calls.py --fix)"
# In CI the native job checks the format, with the toolchain it builds with.
if [ -z "${CI:-}" ]; then
    rc=0; ci/fmt-check.sh || rc=$?
    case $rc in 0) ;; 3) echo "check: Rust formatting not checked" >&2 ;; *) bad "the Rust sources are not formatted" ;; esac
    hook="$(git rev-parse --git-common-dir 2>/dev/null)/hooks/pre-push"
    [ -x "$hook" ] || echo "check: this clone has no pre-push hook: ln -s ../../ci/pre-push .git/hooks/pre-push" >&2
fi
exit $fail
