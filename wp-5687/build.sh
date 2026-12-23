#!/bin/bash
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5687
cd $B/worktrees/wp-5687
$LEAD/scripts/cargo-lane.sh build --release -p kiln_driver --bin kiln > $B/wp-5687-probes$B.log 2>&1
echo "rc=$?" >> $B/wp-5687-probes$B.log
