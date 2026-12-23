#!/bin/bash
P=$B/wp-5656-probes; W=$B/worktrees/wp-5656; L=$LEAD/scripts
source $L/kiln-env.sh $W >/dev/null; cd $W; H=$(git rev-parse --short HEAD)
g() { n=$1; shift; "$L/cargo-lane.sh" "$@" > $P/h-$n.log 2>&1; r=$?; echo "$H $n rc=$r $(grep '^test result' $P/h-$n.log | awk '{p+=$4; f+=$6; i+=$8} END {print p" passed "f" failed "i" ignored"}')" >> $P/gates3.sum; }
g sema-lib test -p kiln_sema --lib
g entry-cost test -p kiln_entry_cost --no-fail-fast
g driver-lib test -p kiln_driver --lib
g carry test -p kiln_driver --test written_refs_carry
g xtask test -p xtask --no-fail-fast
g pch test -p kiln_driver --test pch_snapshot
g bmi test -p kiln_driver --test modules_bmi
g parse test -p kiln_parse --no-fail-fast
echo "done $H" >> $P/gates3.sum
