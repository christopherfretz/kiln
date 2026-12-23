#!/bin/bash
# waitall.sh: ends when the mutant build has ended
until grep -q '^rc=' $B/wp-5610-probes/mut$B.log; do sleep 3; done; tail -3 $B/wp-5610-probes/mut$B.log; $B/wp-5610-probes/mut/run.sh 2>&1 | tee $B/wp-5610-probes/mut/run.log
