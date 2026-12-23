#!/bin/bash
# waits for pid $1, then runs the remaining gates, one gates.sh call each so the order is this one
P=$B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 3; done
shift; for n in "$@"; do $P/gates.sh g5-$n $n; done; echo ALL >> $P/g5-done
