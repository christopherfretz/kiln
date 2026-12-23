#!/bin/bash
# go.sh <log> <cargo args>: start in the background and wait up to 110 s
L=$1; shift; rm -f $B/wp-5619-probes/$L
(nohup $B/wp-5619-probes/cl.sh $L "$@" >/dev/null 2>&1 &)
$B/wp-5619-probes/wait.sh $L ${N:-60}
