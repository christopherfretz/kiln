#!/bin/bash
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5619; cd $B/worktrees/wp-5619
$LEAD/scripts/cargo-lane.sh build --profile harness -p kiln_driver --bins > $B/wp-5619-probes/logs/$1 2>&1; echo "rc=$?" >> $B/wp-5619-probes/logs/$1
