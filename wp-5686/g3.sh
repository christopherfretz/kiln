#!/bin/bash
# after the rest group's cargo has ended: the new test, then the other groups on the committed tree
P=$B/wp-5686-probes; W=$B/worktrees/wp-5685-mut
while ps -eo args | grep -q "^[^ ]*/bin/cargo test --workspace --exclude xtask.*" && [ -n "$(for q in $(ps -eo pid,args | awk '$2 ~ /cargo$/ && /--workspace/ {print $1}'); do readlink /proc/$q/cwd | grep wp-5685-mut; done)" ]; do sleep 5; done
awk '/^test result/{n++;p+=$4;f+=$6;i+=$8} END{printf "rest (24708af3f): %d binaries, %d passed, %d failed, %d ignored\n",n,p,f,i}' $P/ws-rest.log | tee -a $P/ws-results.txt; tail -1 $P/ws-rest.log
$P/b.sh t4.log test -p kiln_driver --test constraint_accounts --no-fail-fast; grep -A12 "^test result\|FAILED\|left:\|right:\|^error" $P/t4.log | cut -c1-500 | head -40
grep -q "^test result: ok" $P/t4.log || exit 1
cd $W; git commit -qam "WP-5686: test lambdas and equality over a PCH and a module

Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>"; git log --oneline -1
bash $P/ws.sh a kiln_parse kiln_codegen xtask kiln_driver
