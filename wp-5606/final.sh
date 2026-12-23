#!/bin/bash
# every gate once on the final merge. cargo gates serial in this script; corpus gates beside it (final-corpus.sh)
cd $B/wp-5606-probes; echo "HEAD $(git -C $B/worktrees/wp-5606 rev-parse HEAD) [$(git -C $B/worktrees/wp-5606 status --short)]"
for f in gates1 gates4 gates7; do : > logs/$f.sum; done
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
./gates1.sh; echo G1; TAIL=6 ./cargo.sh g-entry.log test -p kiln_entry_cost --no-fail-fast; echo ENTRY; ./gates4.sh; echo G4; echo 999999999 > entry.pid; ./gates7.sh; cat logs/gates1.sum logs/gates4.sum logs/gates7.sum; echo FINALDONE
