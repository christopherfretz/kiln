#!/bin/bash
cd $B/worktrees/wp-5606; P=$B/wp-5606-probes; while kill -0 $(cat $P/after-f.pid) 2>/dev/null; do sleep 5; done
source $LEAD/scripts/kiln-env.sh $PWD >/dev/null 2>&1; ulimit -v 8388608; export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
nice -n 15 $P/bin/xtask written-refs census --check --verify --suite conformance --compiler $P/bin/f/kiln++ > $P/logs/census-check.log 2>&1; echo "census rc=$?" >> $P/logs/census-check.log; tail -5 $P/logs/census-check.log; git status --short
