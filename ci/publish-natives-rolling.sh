#!/bin/bash
# Publish each platform's library to refs/natives/main as soon as its CI job has uploaded it, until every build
# job of this run has ended. The publish-natives job still writes the complete set at the end.
#   ci/publish-natives-rolling.sh <source commit>     (GH_TOKEN, GITHUB_REPOSITORY, GITHUB_RUN_ID)
set -euo pipefail
SHA="${1:?source commit}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PARTS="$(mktemp -d)"; trap 'rm -rf "$PARTS"' EXIT
RUN="repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID"
published=""
while :; do
    # Counted before the artifacts are listed, so the last pass sees every upload.
    left="$(gh api "$RUN/jobs?per_page=100" -q '[.jobs[] | select((.name | startswith("native ")) and .name != "native macos-universal" and .status != "completed")] | length')" || left=unknown
    ready=""
    list="$(gh api "$RUN/artifacts?per_page=100" -q '.artifacts[] | select(.name | startswith("natives-")) | "\(.id) \(.name)"' | sort -k2)" || { list=""; left=unknown; }
    while read -r id name; do
        [ -n "$id" ] || continue
        if [ ! -d "$PARTS/$name" ]; then
            rm -rf "$PARTS/$name.tmp"
            if gh api "repos/$GITHUB_REPOSITORY/actions/artifacts/$id/zip" > "$PARTS/$name.zip" \
                && unzip -q "$PARTS/$name.zip" -d "$PARTS/$name.tmp"; then
                mv "$PARTS/$name.tmp" "$PARTS/$name"
            else
                echo "rolling: could not download $name, trying again"; left=unknown; continue
            fi
        fi
        ready="$ready $name"
    done <<< "$list"
    if [ -n "$ready" ] && [ "$ready" != "$published" ]; then
        if bash "$ROOT/ci/publish-natives.sh" --partial "$PARTS" "$SHA"; then published="$ready"; echo "rolling: out:$ready"
        else left=unknown; fi
    fi
    [ "$left" = 0 ] && break
    sleep 60
done
