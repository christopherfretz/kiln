#!/bin/bash
# measure.sh <kiln++>: matrices and comparisons on the committed code (sequential, few threads)
P=$B/wp-5656-probes; K=$1; B=$B/bin/wp5599-c3-release/kiln++; cd $P
for s in 20 17 23; do for l in 22 19; do python3 cond_a.py $K $s $l > cond_a-$s-$l.txt; tail -1 cond_a-$s-$l.txt; done; done > cond_a.sum
(cd r4; for l in 22 19; do for s in 17 20 23; do LV=$l STD=$s python3 run.py $K > head-$l-$s.txt; echo "$l $s $(tail -1 head-$l-$s.txt)"; done; done) > r4.sum
for s in c++17 c++23; do STD=$s ONLY=f3 python3 gen.py m-$s f3=$K c22=clang++-22 c19=clang++-19 | tail -1; done > tab-std.sum
echo done > measure.done
