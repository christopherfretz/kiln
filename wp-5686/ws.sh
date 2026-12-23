#!/bin/bash
# ws.sh <chain name> <group>...   every workspace package, no stop at the first failing binary
echo $$ > $B/wp-5686-probes/ws-$1.pid; shift
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5685-mut
cd $B/worktrees/wp-5685-mut
L=$LEAD/scripts/cargo-lane.sh
for g in "$@"; do
  case $g in
    rest) a="--workspace --exclude xtask --exclude kiln_codegen --exclude kiln_parse --exclude kiln_driver";;
    *) a="-p $g";;
  esac
  s=$(date +%s); $L test $a --no-fail-fast > $B/wp-5686-probes/ws-$g.log 2>&1; rc=$?
  awk -v g=$g -v rc=$rc -v t=$(($(date +%s)-s)) '/^test result/{n++;p+=$4;f+=$6;i+=$8} END{printf "%s rc=%d %ds: %d binaries, %d passed, %d failed, %d ignored\n",g,rc,t,n,p,f,i}' $B/wp-5686-probes/ws-$g.log | tee -a $B/wp-5686-probes/ws-results.txt
  grep -E "^test .* FAILED|^    [a-z_:]+.*$|could not compile|signal:" $B/wp-5686-probes/ws-$g.log | grep -E "FAILED|signal|compile" | sort -u | head -40
done
