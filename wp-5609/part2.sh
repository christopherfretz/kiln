#!/bin/bash
# WP-5609 Part 2. Run only when the host is quiet: through quiet-window.sh, so no build can start.
# usage: part2.sh [--core]
cd $B/wp-5609-probes
# start it as: $LEAD/scripts/quiet-window.sh bash part2.sh --core (that holds every cargo lane)
l=$(cut -d' ' -f1 /proc/loadavg); echo "locks held $(date +%T) load $l"
n=0
while awk -v x="$(cut -d' ' -f1 /proc/loadavg)" 'BEGIN{exit !(x>2)}'; do sleep 10; n=$((n+1)); if [ $n -gt 30 ]; then echo "host still busy after 5 min, load $(cat /proc/loadavg): giving up, nothing measured"; exit 1; fi; done
echo "start $(date +%T) load $(cat /proc/loadavg)"
python3 part2.py $B/wp-5609-probes/part2 5 "$@"; echo "end $(date +%T) load $(cat /proc/loadavg)"
