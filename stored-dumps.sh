#!/bin/bash
# stored-dumps.sh WORKTREE XTASK KILN++ [--outside]
# Runs EVERY conformance test that stores a written-reference dump (directive `written-refs:`),
# found by a search over the whole test tree, at levels 22 and 19. --outside: only those
# outside tests/conformance/written_refs/ (seconds). XTASK must be the worktree's own binary.
# Exit 0 = all pass; otherwise the FAIL lines are printed.
set -u
wt=$(cd "$1" && pwd) || exit 2; xt=$(readlink -f "$2"); k=$(readlink -f "$3"); only=${4:-}
[ -x "$xt" ] && [ -x "$k" ] || { echo "stored-dumps: no xtask or kiln++" >&2; exit 2; }
grep -aq "$wt/" "$xt" || { echo "stored-dumps: $xt was not built in $wt" >&2; exit 2; }
cd "$wt" || exit 2
mapfile -t t < <(grep -rlE '^//@ *written-refs:' tests | sort)
[ "$only" = --outside ] && mapfile -t t < <(printf '%s\n' "${t[@]}" | grep -v '^tests/conformance/written_refs/')
[ ${#t[@]} -gt 0 ] || { echo "stored-dumps: found no test" >&2; exit 2; }
out=$(mktemp -d); rc=0
for l in 22 19; do
  KILN_ORACLE=$l nice -n 10 "$xt" test --compiler "$k" "${t[@]}" >"$out/$l.log" 2>&1; r=$?
  echo "level $l: ${#t[@]} tests, rc=$r: $(grep -E '[0-9]+ passed' "$out/$l.log" | tail -1)"
  [ $r = 0 ] || { rc=1; grep -E '^ *(FAIL|XPASS|error)' "$out/$l.log" | head -40; echo "log: $out/$l.log"; }
done
exit $rc
