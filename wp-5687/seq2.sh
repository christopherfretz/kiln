#!/usr/bin/env bash
cd $B/wp-5687-probes
while [ ! -e seq1.done ]; do sleep 3; done
./lane.sh reltest test --release -p kiln_driver --test startup_facts --no-run
./lane.sh lints xtask ci --step lints
./lane.sh xt test -p xtask --no-fail-fast
./lane.sh doc test -p kiln_driver --doc
echo done > seq2.done
