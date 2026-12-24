#!/usr/bin/env bash
# refs-outside.sh <worktree> <kiln++> [xtask]: tests that check written-reference dumps but live OUTSIDE tests/conformance/written_refs, at 22 and 19.
# The usual golden gate never runs them. JOBS_RUN: the job server's wrapper, if the host has one. Gate for every package that touches rows or keys. xtask has its worktree compiled in: use the package's own.
w=$1; k=$2; x=${3:-${CARGO_TARGET_DIR:-$1/target}/debug/xtask}
cd $w || exit 2; [ -x "$x" ] && [ -x "$k" ] || { echo "no xtask or kiln++: $x $k"; exit 2; }
l=$(git grep -lE 'dump-written-refs|written-ref-keys|written.refs' -- 'tests/conformance/*.cpp' | grep -v '^tests/conformance/written_refs/')
: "${KILN_GCC:?set it to a g++ 16.1}"; export KILN_GCC KILN_REQUIRE_GCC=1; rc=0; o_=$(mktemp)
for o in 22 19; do KILN_ORACLE=$o ${JOBS_RUN:-} $x test --compiler $k $l > $o_ 2>&1 || rc=1; echo "$(basename $w) $(git rev-parse --short=9 HEAD) level $o: $(grep '^test result' $o_) $(grep '^FAIL' $o_ | tr '\n' ' ')"; done
rm -f $o_; exit $rc
