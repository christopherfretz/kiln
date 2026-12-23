#!/bin/bash
cd $B/wp-5606-probes; while kill -0 $(cat chain.pid) 2>/dev/null; do sleep 5; done
echo "HEAD $(git -C $B/worktrees/wp-5606 rev-parse HEAD)"; TAIL=15 ./cargo.sh g-entry.log test -p kiln_entry_cost --no-fail-fast; echo ENTRYDONE
