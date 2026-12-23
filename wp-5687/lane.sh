#!/usr/bin/env bash
# lane.sh <log name> <cargo args>: one cargo call of mine through the lane script
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5687 >/dev/null
cd $B/worktrees/wp-5687
log=$B/wp-5687-probes/$1.log; shift
echo $$ > $log.pid
{ date; $LEAD/scripts/cargo-lane.sh "$@"; echo "rc=$?"; date; } > $log 2>&1
tail -${TAIL:-5} $log
