# wg.sh: wait up to 170 s for a change in the gates summary or the end of the sweep
S=$B/wp-5613-probes/gates/summary; n=$(wc -l < $S); for i in $(seq 34); do [ $(wc -l < $S) -gt $n ] && break; grep -q ALLDONE $S && grep -q '^rc=' $B/wp-5613-probes/sweepfull.log && break; sleep 5; done
date +%T; tail -n 1 $S | cut -c1-200; tail -c 150 $B/wp-5613-probes/sweepfull.log | tail -1; grep -c '^test result' $B/wp-5613-probes/gates/driver-parse-xtask-cost.log; grep -a "FAILED\|panicked" $B/wp-5613-probes/gates/driver-parse-xtask-cost.log | head -5
