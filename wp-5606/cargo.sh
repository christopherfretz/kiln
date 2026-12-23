#!/bin/bash
# cargo.sh <log> <cargo args...>: one cargo call through the lane in wp-5606's worktree
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5606 >/dev/null 2>&1
cd $B/worktrees/wp-5606 || exit 1
L=$B/wp-5606-probes/logs/$1; shift; mkdir -p $B/wp-5606-probes/logs
$LEAD/scripts/cargo-lane.sh "$@" > "$L" 2>&1; echo "rc=$?" >> "$L"; tail -${TAIL:-25} "$L"
