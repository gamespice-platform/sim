#!/bin/bash
# Refuses leftover merge conflict markers in tracked text files (04e2311 reached main with them in gs_sim_api.gd).
#   ci/conflict-check.sh            this checkout's tracked files, as they are on disk
#   ci/conflict-check.sh COMMIT     that commit's tree, whatever is checked out (ci/pre-push)
# Exit 0 clean, 1 markers found (listed), 2 git could not search.
set -uo pipefail
# Not a bare =======: that can underline a Markdown heading, and a conflict always has the other two.
rc=0; found="$(git grep -nIE '^(<{7}|>{7}|[|]{7})( |$)' ${1:+"$1"} --)" || rc=$?
case $rc in
    0) printf '%s\n' "$found" >&2; echo "conflict-check: resolve the conflict, then commit" >&2; exit 1 ;;
    1) exit 0 ;;
    *) echo "conflict-check: git grep failed" >&2; exit 2 ;;
esac
