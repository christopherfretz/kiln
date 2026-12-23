#!/bin/bash
# serial gates, one cargo call at a time; every summary line goes to logs/gates1.sum
cd $B/wp-5606-probes; S=logs/gates1.sum; : > $S
g(){ n=$1; shift; TAIL=1 ./cargo.sh g-$n.log "$@" >/dev/null; echo "== $n: $* => $(tail -1 logs/g-$n.log)" >> $S
  grep -E "^test result|^error|FAILED|failed$|panicked|passed;" logs/g-$n.log | sort | uniq -c | sort -rn | head -${H:-12} >> $S; }
g lints xtask ci --step lints
g late test -p kiln_driver --test late_definition_locals
g xtask test -p xtask
echo ALLDONE >> $S
