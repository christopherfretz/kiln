#!/bin/bash
# conf.sh <log> <args>: xtask test with the copied binaries
cd $B/worktrees/wp-5560; export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
L=$B/wp-5560-probes/$1; shift
$B/wp-5560-probes/bin/xtask test --compiler $B/wp-5560-probes/bin/kiln++ "$@" > $L 2>&1; echo "rc=$?" >> $L
