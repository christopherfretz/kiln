#!/bin/bash
# done by after-f.sh (corpus.sh)
until grep -q ALLDONE $B/wp-5606-probes/logs/gates2.sum 2>/dev/null; do sleep 5; done
