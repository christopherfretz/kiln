#!/bin/bash
# WP-5604 wall-time runs: switch on against off (KILN_STARTUP_SUMMARY=0), RUNS interleaved runs
# of every unit in wall.list, one process at a time. Needs a quiet host.
cd $B/wp-5604-probes || exit 1
python3 cost.py bin3/kiln++ wall cost.wall.tsv ${RUNS:-5} wall.list | tee cost.wall.txt
