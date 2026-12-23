#!/bin/bash
# cg.sh <log> <cargo args>: one cargo call, waits and prints errors
L=$B/wp-5613-probes/r2/$1; shift
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613 >/dev/null; cd $B/worktrees/wp-5613
$LEAD/scripts/cargo-lane.sh "$@" > $L 2>&1; echo rc=$? >> $L
grep -E "^(error|warning: unus)|^rc|panicked|FAILED|failed$|test result" -A12 $L | cut -c1-220 | head -${N:-70}
