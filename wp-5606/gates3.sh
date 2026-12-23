#!/bin/bash
# whole-corpus keys sweep, main (A) against this side (B); waits for gates2 so the two do not compete
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5606 >/dev/null 2>&1
P=$B/wp-5606-probes; until grep -q ALLDONE $P/logs/gates2.sum; do sleep 5; done
cd $B/worktrees/wp-5606; export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
for s in A:$B/bin/main-15068a2d8/kiln++ B:$P/bin/m/kiln++; do KILN_CXX19_KILN=${s#*:} $P/bin/xtask test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance > $P/logs/c-sweepall-${s%%:*}.log 2>&1; done
diff <(grep census $P/logs/c-sweepall-A.log) <(grep census $P/logs/c-sweepall-B.log) && echo "census lines same"; grep -h "test result" $P/logs/c-sweepall-A.log $P/logs/c-sweepall-B.log; grep -h "^FAIL" $P/logs/c-sweepall-B.log | head
