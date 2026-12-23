#!/bin/bash
# waits for pid $1, then runs the in-place gate again
P=$B/wp-5560-probes
while [ -d /proc/$1 ]; do sleep 3; done
$P/gates.sh g4 inplace
