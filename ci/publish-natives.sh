#!/bin/bash
# Publish the libraries CI built from main to refs/natives/main, where gs-bootstrap reads them without a tag.
# One parentless commit: the per-platform zips, SHA256SUMS.natives and COMMIT (the source commit). A single
# ref update, so a reader never sees half a set. Deliberately not a GitHub release: the content site syncs
# the releases list (and stops at its newest entry), and not a branch or tag: clones never fetch this ref.
# Read it with `git ls-remote <repo> refs/natives/main`, then raw.githubusercontent.com/<org>/<repo>/<that sha>/<file>.
#   ci/publish-natives.sh <dir holding natives-<platform>/ from ci/package.sh> <source commit>
set -euo pipefail
PARTS="$(cd "${1:?parts dir}" && pwd)"; SHA="${2:?source commit}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; cd "$ROOT"
REF=refs/natives/main; REMOTE="${NATIVES_REMOTE:-origin}"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
mkdir "$T/set"
# Every platform in ci/targets.tsv, built from this commit and matching its own checksum, or nothing.
for p in $(awk -F'\t' '$0!~/^#/{print $1}' ci/targets.tsv); do
    zip="gs_sim-0.0.0-main.g${SHA:0:12}-$p.zip"
    [ -f "$PARTS/natives-$p/$zip" ] || { echo "publish-natives: $zip is missing, nothing published" >&2; exit 1; }
    (cd "$PARTS/natives-$p" && sha256sum --quiet -c SHA256SUMS)
    cp "$PARTS/natives-$p/$zip" "$T/set/"
done
(cd "$T/set" && sha256sum ./*.zip | sed 's| \./| |' > SHA256SUMS.natives)
echo "$SHA" > "$T/set/COMMIT"
# A slow older run must not replace a newer set.
old="$(git ls-remote "$REMOTE" "$REF" | cut -f1)"
if [ -n "$old" ]; then
    git fetch -q --no-tags "$REMOTE" "$REF"
    prev="$(git show "$old:COMMIT")"
    if [ "$prev" != "$SHA" ] && git merge-base --is-ancestor "$SHA" "$prev" 2>/dev/null; then
        echo "publish-natives: $REF already holds the newer ${prev:0:12}, left alone"; exit 0
    fi
fi
export GIT_INDEX_FILE="$T/index"
for f in "$T/set"/*; do
    git update-index --add --cacheinfo "100644,$(git hash-object -w --no-filters "$f"),$(basename "$f")"
done
# Authored as the source commit's author.
GIT_AUTHOR_NAME="$(git log -1 --format=%an "$SHA")"; GIT_AUTHOR_EMAIL="$(git log -1 --format=%ae "$SHA")"
export GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
new="$(git commit-tree "$(git write-tree)" -m "natives of main at $SHA")"
git push -q --force-with-lease="$REF:$old" "$REMOTE" "$new:$REF"
echo "publish-natives: $REF -> ${new:0:12} (source ${SHA:0:12})"
