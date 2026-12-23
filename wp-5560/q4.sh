#!/bin/bash
P=$B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 3; done; shift
for n in "$@"; do $P/gates.sh g6-$n $n; done; echo ALL >> $P/g6-done
