#!/bin/bash
# heavy cargo lanes, serial, after gates1; summary in logs/gates5.sum
cd $B/wp-5606-probes; S=logs/gates5.sum; : > $S
until grep -q ALLDONE logs/gates4.sum; do sleep 3; done
g(){ n=$1; shift; TAIL=1 ./cargo.sh g-$n.log "$@" >/dev/null; echo "== $n: $* => $(tail -1 logs/g-$n.log) ; ok-binaries $(grep -c '^test result: ok' logs/g-$n.log) passed $(grep '^test result' logs/g-$n.log | awk '{s+=$4;f+=$6}END{print s" failed "f}')" >> $S
  grep -E "^test .*FAILED|^error" logs/g-$n.log | sort -u | head -12 >> $S; }
g late2 test -p kiln_driver --test late_definition_locals
g lints2 xtask ci --step lints
echo ALLDONE >> $S
