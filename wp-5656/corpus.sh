#!/bin/bash
# corpus.sh <kiln++> <log> [xtask test args...]
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5656 >/dev/null
cd $B/worktrees/wp-5656; k=$1; l=$2; shift 2
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
${XT:-$B/wp-5656-probes/bin-f3/xtask} test --compiler "$k" "$@" > "$l" 2>&1; echo "rc=$?" >> "$l"
