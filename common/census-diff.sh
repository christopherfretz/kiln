#!/usr/bin/env bash
# census-diff.sh <xtask binary> <kiln++ of main> <kiln++ of the head>      (run in the head's worktree)
# The written-reference census of every suite, main against the head. `conformance` must pass for the head by itself.
# The stored baselines of the two header suites were recorded with other headers, so on another host they fail for main as well:
# there the difference between the two outputs is the result, and a stored baseline is edited by exactly that difference, by hand.
# The baselines themselves are the head's in both runs.
set -u
X=$(realpath "$1") M=$(realpath "$2") H=$(realpath "$3"); T=$(mktemp -d); rc=0
[ -d tests/written_refs_census ] || { echo "run it in a kiln checkout"; exit 2; }
"$X" written-refs census --suite conformance --check --verify --compiler "$H" > "$T/conformance" 2>&1
r=$?; echo "conformance: head exit $r"; [ $r = 0 ] || { rc=1; tail -20 "$T/conformance"; }
for s in libstdcxx libcxx; do
  for k in main head; do
    [ $k = main ] && C=$M || C=$H
    "$X" written-refs census --suite $s --check --verify --compiler "$C" > "$T/$s.$k" 2>&1; echo "$s: $k exit $?, $(wc -l < "$T/$s.$k") lines"
    sed "s#$C#KILN#g" "$T/$s.$k" > "$T/$s.$k.cmp"
  done
  if diff "$T/$s.main.cmp" "$T/$s.head.cmp" > "$T/$s.diff"; then echo "$s: no difference"; else rc=1; echo "$s: DIFFERENT"; head -40 "$T/$s.diff"; fi
done
echo "files: $T"; exit $rc
