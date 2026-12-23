#!/bin/bash
# w.sh <log> : wait up to 165 s for "rc="
L=$B/wp-5560-probes/$1; for i in $(seq 1 27); do grep -q "^rc=" $L 2>/dev/null && break; sleep 5; done
grep "^error" -A14 $L | head -${2:-60}; grep "^test result\|FAILED" $L; tail -2 $L | cut -c1-200
