#!/bin/bash
# finishes gates3.sh, which was killed: waits for side A's own result (pid 3190236), runs side B only, then compares
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5606 >/dev/null 2>&1
P=$B/wp-5606-probes; A=$P/logs/c-sweepall-A.log
while [ -d /proc/3190236 ] && ! grep -q "^test result" $A; do sleep 5; done; sleep 3
grep -q "^test result" $A || { echo "side A ended WITHOUT a test result: rerun A"; exit 1; }
cd $B/worktrees/wp-5606; export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
KILN_CXX19_KILN=$P/bin/m/kiln++ $P/bin/xtask test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance > $P/logs/c-sweepall-B.log 2>&1; echo "B rc=$?"
diff <(grep census $P/logs/c-sweepall-A.log) <(grep census $P/logs/c-sweepall-B.log) && echo "census lines same"; for s in A B; do echo "$s $(grep 'test result' $P/logs/c-sweepall-$s.log)"; grep "^FAIL" $P/logs/c-sweepall-$s.log | head; done
