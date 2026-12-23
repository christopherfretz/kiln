#!/bin/bash
# conf.sh: conformance whole at 22 and 19, written_refs against both oracles, keys sweep; binary bin-rel (release, code = HEAD)
P=$B/wp-5656-probes; K=$P/bin-rel/kiln++; S=$P/conf.sum; : > $S
r() { l=$1; shift; "$@"; echo "$l $(grep '^test result' $P/$l.log | tail -1) $(tail -1 $P/$l.log)" >> $S; }
r conf22 bash $P/corpus.sh $K $P/conf22.log tests/conformance
r conf19 bash $P/corpus.sh $K $P/conf19.log --oracle clang++-19 tests/conformance
r wr22 bash $P/corpus.sh $K $P/wr22.log --oracle clang++-22 tests/conformance/written_refs
r wr19 bash $P/corpus.sh $K $P/wr19.log --oracle clang++-19 tests/conformance/written_refs
export KILN_CXX19_KILN=$K
r sweep bash $P/corpus.sh $LEAD/scripts/kiln-cxx19.sh $P/sweep.log --written-ref-keys-sweep tests/conformance
echo done >> $S
