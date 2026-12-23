#!/bin/bash
# step 1: new test, bins, the refusal tests, then nothing else
P=$B/wp-5560-probes; S=$P/s1-sum.log; : > $S
g(){ n=$1; shift; $P/b.sh fin/$n.log "$@"; echo "$(date +%T) $n $(tail -1 $P/fin/$n.log) passed=$(grep '^test result' $P/fin/$n.log | awk '{s+=$4} END {print s+0}') failed=$(grep -c '^test .*FAILED' $P/fin/$n.log)" >> $S; }
g s1-ops test -p kiln_parse --no-fail-fast --test reflect_operand_refs
g s1-bins build --bins -p kiln_driver -p xtask
cp $B/target-wp-5560/debug/kiln++ $B/target-wp-5560/debug/kiln $B/target-wp-5560/debug/xtask $P/bin/final/
g s1-pch test -p kiln_driver --no-fail-fast --test pch_snapshot snapshot_without
g s1-bmi test -p kiln_driver --no-fail-fast --test modules_bmi kind2_
echo ALL >> $S
