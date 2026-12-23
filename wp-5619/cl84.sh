#!/bin/bash
# usage: cl.sh <log> <cargo args...>   (cargo in the wp-5619 worktree through the lanes)
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5619-m84
cd $B/worktrees/wp-5619-m84
log=$B/wp-5619-probes/$1; shift
$LEAD/scripts/cargo-lane.sh "$@" > "$log" 2>&1
echo "rc=$?" >> "$log"; tail -40 "$log"
