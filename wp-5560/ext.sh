#!/bin/bash
P=$B/wp-5560-probes; cd $B/worktrees/wp-5560; ulimit -v 8388608
nice -n 15 $P/bin/xtask extents --kiln $P/bin/kiln++ -j 6 > $P/extents.log 2>&1; echo "rc=$?" >> $P/extents.log
