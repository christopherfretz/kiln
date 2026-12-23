#!/bin/bash
# b.sh <log> <cargo args>: cargo in the wp-5686 worktree through the lane
L=$1; shift; source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5685-mut >/dev/null; cd $B/worktrees/wp-5685-mut
$LEAD/scripts/cargo-lane.sh "$@" > $B/wp-5686-probes/$L 2>&1; rc=$?; echo "$L rc=$rc $(date +%T)"
