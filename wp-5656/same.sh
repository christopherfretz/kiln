#!/bin/bash
# same.sh: after rel2 and the base comparison: commit 415c9885a (bin-rel) against d5e3f994c (bin-rel2), then conformance on d5e3f994c
P=$B/wp-5656-probes; cd $P; export TMP5656=$P$T; ulimit -v 8388608
until grep -q "^rc=" rel2-build.log; do sleep 5; done
grep -q "^rc=0" rel2-build.log || exit 1
for l in 22 19; do DIRS="tests/conformance tests/differential tests/codegen tests/c" nice -n 15 python3 difftest.py $P/bin-rel/kiln++ $P/bin-rel2/kiln++ 8 ir,refs $l > same-$l.txt 2> same-$l.err; done
DIRS=tests/stress nice -n 15 python3 difftest.py $P/bin-rel/kiln++ $P/bin-rel2/kiln++ 2 ir 22 > same-stress.txt 2>&1
ps -eo pid,ppid,args | awk '$2==1' | grep "wp-5656-probes/bin-rel" > same-orphans.txt; touch same.done
