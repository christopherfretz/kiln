#!/bin/bash
# usage: b.sh <log> <cargo args>
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5560
cd $B/worktrees/wp-5560
log=$B/wp-5560-probes/$1; shift
$LEAD/scripts/cargo-lane.sh "$@" >$log 2>&1; rc=$?
echo "rc=$rc" >>$log
