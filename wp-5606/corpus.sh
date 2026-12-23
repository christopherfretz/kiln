#!/bin/bash
# corpus gates with prebuilt binaries (no cargo); summary in logs/gates2.sum
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5606 >/dev/null 2>&1
cd $B/worktrees/wp-5606; P=$B/wp-5606-probes; K=$P/bin/m/kiln++; X=$P/bin/xtask; S=$P/logs/gates2.sum; : > $S
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
g(){ n=$1; shift; env $E "$@" > $P/logs/c-$n.log 2>&1; echo "== $n rc=$? : $(grep -E 'passed' $P/logs/c-$n.log | tail -1)" >> $S; grep -E "^(FAIL|XPASS|CRASH|ICE)" $P/logs/c-$n.log | head -15 >> $S; }
E=KILN_ORACLE=22 g conf22 $X test --compiler $K tests/conformance
E=KILN_ORACLE=19 g conf19 $X test --compiler $K tests/conformance
E=A=1 g diff-stress $X test --compiler $K tests/differential tests/stress
E=A=1 g clang22-expr.const $X test --compiler clang++-22 tests/conformance/expr.const
E=A=1 g clang19-expr.const $X test --compiler clang++-19 tests/conformance/expr.const
E=A=1 g wrefs $X test --compiler $K tests/conformance/written_refs
E=A=1 g wrefs-bmi1 $X test --compiler $K --bmi-kind 1 tests/conformance/written_refs
E=A=1 g wrefs-bmi2 $X test --compiler $K --bmi-kind 2 tests/conformance/written_refs
E=KILN_CXX19_KILN=$K g keys-sweep $X test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance/written_refs
E=A=1 g pch-snapshot $X test --compiler $K --pch-diff snapshot tests/conformance
E=A=1 g pch-replay $X test --compiler $K --pch-diff replay tests/conformance
echo ALLDONE >> $S
