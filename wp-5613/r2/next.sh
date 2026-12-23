#!/bin/bash
cd $B/wp-5613-probes/r2
while kill -0 $(cat after.pid) 2>/dev/null; do sleep 3; done
grep -q "attack runs=[1-9][0-9]* differences=0" after.log || { echo "attack not clean: not started"; exit 1; }
setsid nohup bash chain.sh > chain.log 2>&1 &
setsid nohup bash ../gates.sh > ../gates/log 2>&1 &
echo started
