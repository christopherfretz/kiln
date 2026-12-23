#!/bin/bash
P=$B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 3; done; ulimit -v 16777216; cd $B/worktrees/wp-5560
KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 nice -n 15 $P/bin/xtask written-refs census --check --verify --suite conformance --compiler $P/bin/fin/kiln++ > $P/census-fin.log 2>&1; echo "rc=$?" >> $P/census-fin.log
