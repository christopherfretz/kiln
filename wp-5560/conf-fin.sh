#!/bin/bash
P=$B/wp-5560-probes; ulimit -v 16777216; cd $B/worktrees/wp-5560; export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1

X=$P/bin/final/xtask; K=$P/bin/relfin/kiln++
r(){ n=$1; shift; nice -n 15 "$@" > $P/fin/$n.log 2>&1; rc=$?; echo "$n rc=$rc $(grep '^test result' $P/fin/$n.log)" >> $P/conf-fin-sum.log; }
: > $P/conf-fin-sum.log
r l19 env KILN_ORACLE=19 $X test --compiler $K tests/conformance
r l22 $X test --compiler $K tests/conformance
r b1 $X test --compiler $K --bmi-kind 1 tests/conformance/written_refs
r b2 $X test --compiler $K --bmi-kind 2 tests/conformance/written_refs
r census $X written-refs census --check --verify --suite conformance --compiler $K
echo ALL >> $P/conf-fin-sum.log
