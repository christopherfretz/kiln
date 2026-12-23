#!/bin/bash
# when the release build is there: keys pass with it, then level 19/22, bmi kinds, census
P=$B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 3; done
tail -1 $P/fin/rel.log | grep -q "rc=0" || exit 1
mkdir -p $P/bin/relfin $P/corpus/fixr-1; cp $B/target-wp-5560/release/kiln++ $B/target-wp-5560/release/kiln $P/bin/relfin/
cd $P; nice -n 15 python3 caretsweep.py $P/bin/relfin/kiln++ corpus/fixr-1 1 > caretsweepr.txt 2>&1; echo done >> caretsweepr.txt
exec $P/conf-fin.sh
