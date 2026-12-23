#!/usr/bin/env bash
cd $B/worktrees/wp-5687/crates/kiln_driver
ulimit -v 34000000
KILN_STARTUP_CORPUS=all KILN_STARTUP_UNITS=$B/wp-5687-probes/units19b.txt timeout 5400 nice -n 15 $B/wp-5687-probes/h1/startup_facts --exact the_call_answers_as_the_option_does --nocapture > $B/wp-5687-probes/callall3.log 2>&1
echo rc=$? >> $B/wp-5687-probes/callall3.log
