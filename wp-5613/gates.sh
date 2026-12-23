# gates.sh (reduced, coordinator's order): serial gates, logs in gates/
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613
L=$LEAD/scripts/cargo-lane.sh; O=$B/wp-5613-probes/gates
g() { n=$1; shift; "$@" > $O/$n.log 2>&1; echo "$n rc=$? | $(grep -aE '^test result' $O/$n.log | awk '{p+=$4;f+=$6} END{print p" passed "f" failed in "NR" binaries"}') | $(grep -aE 'passed;' $O/$n.log | tail -1)" >> $O/summary; }
echo $$ > $O/pid; : > $O/summary
git rev-parse HEAD >> $O/summary; git status --porcelain >> $O/summary
g fmt cargo fmt --check
g driver-lib $L test -p kiln_driver --lib
g driver-parse-xtask-cost $L test -p kiln_driver -p kiln_parse -p xtask -p kiln_entry_cost --no-fail-fast
g lints $L xtask ci --step lints
g refs $L xtask test tests/conformance/written_refs
export KILN_ORACLE=19; g refs19 $L xtask test tests/conformance/written_refs; unset KILN_ORACLE
g census $L xtask written-refs census --check --verify --suite conformance --compiler $B/target-wp-5613/debug/kiln++
g sema-lib $L test -p kiln_sema --lib
echo ALLDONE >> $O/summary
