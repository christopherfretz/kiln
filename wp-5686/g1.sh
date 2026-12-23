#!/bin/bash
P=$B/wp-5686-probes; cd $P
[ -z "$(git -C $B/worktrees/wp-5685-mut diff --name-only)" ] || { echo dirty; exit 1; }
$P/b.sh g1-ca.log test -p kiln_driver --test constraint_accounts --no-fail-fast; grep "^test result\|FAILED" $P/g1-ca.log
$P/b.sh g1-lints.log xtask ci --step lints; tail -2 $P/g1-lints.log
bash $P/ws.sh a rest kiln_parse kiln_codegen xtask kiln_driver
