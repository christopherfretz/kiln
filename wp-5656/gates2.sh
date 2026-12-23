#!/bin/bash
P=$B/wp-5656-probes; W=$B/worktrees/wp-5656; L=$LEAD/scripts
source $L/kiln-env.sh $W >/dev/null; cd $W
$L/cargo-lane.sh xtask ci --step lints > $P/g-lints2.log 2>&1; echo "lints2 rc=$?" >> $P/gates2.sum
