#!/bin/bash
P=$B/wp-5686-probes
$P/b.sh g1-ca.log test -p kiln_driver --test constraint_accounts --no-fail-fast; grep "^test result\|FAILED\|^error" $P/g1-ca.log
$P/b.sh g1-lints.log xtask ci --step lints; tail -2 $P/g1-lints.log
