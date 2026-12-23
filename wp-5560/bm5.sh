#!/bin/bash
while [ -d /proc/$1 ]; do sleep 2; done; exec $B/wp-5560-probes/bm4.sh
