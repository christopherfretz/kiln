#!/bin/bash
cd $B/wp-5560-probes
for k in 0 1; do for w in main new; do
 K=$B/wp-5560-probes/bin/kiln++; [ $w = main ] && K=$B/bin/main-301d44dbb/kiln++
 [ -f corpus/$w-$k/index.tsv ] && [ $w = main ] && continue
 nice python3 corpus.py $K corpus/$w-$k $k
done; done; echo done > corpus/done
