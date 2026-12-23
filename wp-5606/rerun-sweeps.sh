#!/bin/bash
ulimit -v 8388608; cd $B/wp-5606-probes; K=$PWD/bin/f/kiln++; W=$B/wp-5584-probes/c2n/kiln++
for l in 19 22; do python3 irsweep2.py $W $K logs/irs2-wf-$l.txt -fclang-compat=$l 2> logs/irs2-abn-$l.txt; echo "level $l abnormal: $(wc -l < logs/irs2-abn-$l.txt)"; cut -c1-200 logs/irs2-abn-$l.txt | head -20; grep -vE " stderr " logs/irs2-wf-$l.txt; python3 stderrcmp.py $W $K logs/irs2-wf-$l.txt -fclang-compat=$l; done; echo RERUNDONE
