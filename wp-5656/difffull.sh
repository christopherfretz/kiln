#!/bin/bash
P=$B/wp-5656-probes; cd $P; export TMP5656=$P$T; B=$B/bin/wp5599-c3-release/kiln++; N=$P/bin-rel/kiln++; ulimit -v 8388608
rm -f diff.done
DIRS="tests/conformance tests/differential tests/codegen tests/c" nice -n 15 python3 difftest.py $B $N 8 "" 22 > diff-full22.txt 2> diff-full22.err
DIRS=tests/stress nice -n 15 python3 difftest.py $B $N 2 ir 22 > diff-stress-ir.txt 2> diff-stress-ir.err
ps -eo pid,ppid,args | awk '$2==1' | grep -E "bin-rel/kiln|wp5599-c3-release/kiln" > diff-orphans.txt; touch diff.done
