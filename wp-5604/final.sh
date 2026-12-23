#!/bin/bash
# all agreement runs with the final binary
cd $B/wp-5604-probes; K=$PWD/bin3/kiln++
for l in allstd support142 more probes; do bash facts.sh $K $l.list out3/$l & done; wait
for p in cl.a?; do bash facts.sh $K $p out3/corpus & done; wait
sed 's/\t/\t-fclang-compat=19 /' corpus.list > corpus19.list; split -n l/8 corpus19.list cn.
for p in cn.a?; do bash facts.sh $K $p out3/corpus19 & done; wait
for l in allstd support142 more probes corpus corpus19; do python3 cmp.py out3/$l > out3/$l.cmp; echo "$l $(tail -1 out3/$l.cmp)"; done
sed "s#'out/#'out3/#" irbits.py > irbits3.py; python3 irbits3.py > irbits3.out
