#!/bin/bash
P=$B/wp-5686-probes
$P/b.sh probe-build.log build -p kiln_driver --bins
grep -A9 '^error' $P/probe-build.log | head -40; tail -2 $P/probe-build.log
