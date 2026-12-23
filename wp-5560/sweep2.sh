#!/bin/bash
P=$B/wp-5560-probes
while [ ! -f $P/corpus/main-1/index.tsv ]; do sleep 5; [ -d /proc/$(cat $P/sweep.pid) ] || break; done
$P/sweep1.sh $P/bin/rel/kiln++ new-0 0
$P/sweep1.sh $P/bin/rel/kiln++ new-1 1
for k in 0 1; do python3 $P/corpus-cmp.py $k > $P/corpus/summary-$k.txt 2>&1; done; echo done >> $P/corpus/log
