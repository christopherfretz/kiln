#!/bin/bash
cd $B/wp-5606-probes; ulimit -v 8388608; echo "HEAD $(git -C $B/worktrees/wp-5606 rev-parse HEAD)"; echo 999999999 > after-f.pid
nice -n 15 ./corpus.sh; cat logs/gates2.sum; nice -n 15 ./gates3b.sh; ./census.sh; echo CORPUSDONE
