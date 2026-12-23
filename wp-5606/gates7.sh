#!/bin/bash
# the rest of every package that depends on the change, after entry.sh
cd $B/wp-5606-probes; while kill -0 $(cat entry.pid) 2>/dev/null; do sleep 5; done; S=logs/gates7.sum; : > $S
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
g(){ n=$1; shift; TAIL=1 ./cargo.sh g-$n.log "$@" >/dev/null; echo "== $n: $* => $(tail -1 logs/g-$n.log) ; ok-binaries $(grep -c '^test result: ok' logs/g-$n.log) passed $(grep '^test result' logs/g-$n.log | awk '{s+=$4;f+=$6}END{print s" failed "f}')" >> $S
  grep -E "^test .*FAILED|^error" logs/g-$n.log | sort -u | head -12 >> $S; }
g ast-all test -p kiln_ast --no-fail-fast
g oven-all test -p kiln_oven --no-fail-fast
g abi-all test -p kiln_abi --no-fail-fast
g driver-all test -p kiln_driver --no-fail-fast
echo ALLDONE >> $S
