#!/bin/bash
P=$B/wp-5560-probes; ulimit -v 8388608
X="written-refs census --suite conformance"
F=tests/written_refs_census/conformance-written-refs.txt
cd $B/wp-5560-mut; nice -n 15 $B/target-wp-5560-mut/debug/xtask $X --update --compiler $B/bin/main-301d44dbb/kiln++ > $P/census-main.log 2>&1; echo "rc=$?" >> $P/census-main.log; cp $F $P/census-main.txt
cd $B/worktrees/wp-5560; nice -n 15 $P/bin/xtask $X --update --compiler $P/bin/kiln++ > $P/census-head.log 2>&1; echo "rc=$?" >> $P/census-head.log; cp $F $P/census-head.txt; echo done > $P/census3.done
