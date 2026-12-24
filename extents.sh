#!/bin/bash
# extents.sh WORKTREE XTASK KILN++ [BASE]: expression extents of the branch's added and changed conformance tests. Must say "0 mismatches".
# XTASK must be built in WORKTREE (its root is compiled in). CI's kiln-22 lanes run this over all tests; a new test can fail it through a fault of main.
set -u
W=$(realpath "$1") X=$(realpath "$2") K=$(realpath "$3"); cd "$W" || exit 2
LC_ALL=C grep -aq "$W/xtask" "$X" || { echo "$X was not built in $W" >&2; exit 2; }
B=${4:-$(git merge-base HEAD origin/main)}
mapfile -t F < <(git diff --name-only --diff-filter=AM "$B" HEAD -- tests/conformance | grep '\.cpp$' | grep -v /Inputs/)
[ ${#F[@]} -gt 0 ] || { echo "no changed tests"; exit 0; }
o=$("$X" extents --kiln "$K" -j 3 "${F[@]}" 2>&1); rc=$?
echo "$o" | grep '^mismatch ' | sort -u | head -20
echo "${#F[@]} changed tests: $(echo "$o" | grep 'units,' | tail -1) (rc=$rc). Tests with a system header or more than one unit are left out by xtask."
exit $rc
