#!/bin/bash
# gates.sh: the whole-package gates on the worktree's HEAD, one cargo call at a time; summary in gates.sum
P=$B/wp-5656-probes; W=$B/worktrees/wp-5656; L=$LEAD/scripts
source $L/kiln-env.sh $W >/dev/null; cd $W; H=$(git rev-parse --short HEAD); echo "HEAD $H" >> $P/gates.sum
g() { n=$1; shift; "$@" > $P/g-$n.log 2>&1; r=$?; echo "$H $n rc=$r $(grep '^test result' $P/g-$n.log | awk '{p+=$4; f+=$6; i+=$8} END {print p" passed "f" failed "i" ignored"}')" >> $P/gates.sum; }
g fmt cargo fmt --check
g sema-lib $L/cargo-lane.sh test -p kiln_sema --lib
g driver-lib $L/cargo-lane.sh test -p kiln_driver --lib
g carry $L/cargo-lane.sh test -p kiln_driver --test written_refs_carry
g pch $L/cargo-lane.sh test -p kiln_driver --test pch_snapshot
g bmi $L/cargo-lane.sh test -p kiln_driver --test modules_bmi
g parse $L/cargo-lane.sh test -p kiln_parse --no-fail-fast
g xtask $L/cargo-lane.sh test -p xtask --no-fail-fast
g lints $L/cargo-lane.sh xtask ci --step lints
echo "gates done $H" >> $P/gates.sum
