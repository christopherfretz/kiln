#!/bin/bash
# heavy cargo lanes, serial, after gates1; summary in logs/gates4.sum
cd $B/wp-5606-probes; S=logs/gates4.sum; : > $S
until grep -q ALLDONE logs/gates1.sum; do sleep 3; done
g(){ n=$1; shift; TAIL=1 ./cargo.sh g-$n.log "$@" >/dev/null; echo "== $n: $* => $(tail -1 logs/g-$n.log) ; ok-binaries $(grep -c '^test result: ok' logs/g-$n.log) passed $(grep '^test result' logs/g-$n.log | awk '{s+=$4;f+=$6}END{print s" failed "f}')" >> $S
  grep -E "^test .*FAILED|^error" logs/g-$n.log | sort -u | head -12 >> $S; }
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
KILN_ORACLE=22 g ir22 test -p kiln_codegen --test ir_vs_clang
KILN_ORACLE=19 g ir19 test -p kiln_codegen --test ir_vs_clang
g codegen test -p kiln_codegen --no-fail-fast
g sema test -p kiln_sema --no-fail-fast
g parse test -p kiln_parse --no-fail-fast
echo ALLDONE >> $S
