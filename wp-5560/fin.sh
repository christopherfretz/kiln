#!/bin/bash
# fin.sh: every gate at the final head
P=$B/wp-5560-probes; W=$B/worktrees/wp-5560; S=$P/fin-sum.log; git -C $W rev-parse HEAD > $S
g(){ n=$1; shift; $P/b.sh fin/$n.log "$@"; echo "$(date +%T) $n $(tail -1 $P/fin/$n.log) passed=$(grep '^test result' $P/fin/$n.log | awk '{s+=$4} END {print s+0}') failed=$(grep -c '^test .*FAILED' $P/fin/$n.log)" >> $S; }
g lints xtask ci --step lints
g dlib test -p kiln_driver --lib
g bmi test -p kiln_driver --no-fail-fast --test modules_bmi image_
g cutrows test -p kiln_driver --test front_end_cut_rows
g driver test -p kiln_driver --no-fail-fast
g parse test -p kiln_parse --no-fail-fast
g xtask test -p xtask --no-fail-fast
g ecost test -p kiln_entry_cost --no-fail-fast
g rest test --workspace --no-fail-fast --exclude kiln_driver --exclude kiln_parse --exclude xtask --exclude kiln_entry_cost
echo ALL >> $S
