#!/bin/bash
# conf2.sh: conformance at 22 and 19 on d5e3f994c; `prlimit` is not set: xtask limits each compiler itself
P=$B/wp-5656-probes; K=$P/bin-rel2/kiln++; S=$P/conf2.sum; : > $S
until grep -q "^rc=" $P/rel2-build.log && [ -e $P/diff.done ]; do sleep 5; done; grep -q "^rc=0" $P/rel2-build.log || exit 1
r() { l=$1; shift; nice -n 15 "$@"; echo "$l $(grep '^test result' $P/$l.log | tail -1) $(tail -1 $P/$l.log)" >> $S; }
r k22 bash $P/corpus.sh $K $P/k22.log --jobs 4 tests/conformance
r k19 bash $P/corpus.sh $K $P/k19.log --oracle clang++-19 --jobs 4 tests/conformance
echo done >> $S
