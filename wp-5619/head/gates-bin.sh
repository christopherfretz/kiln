#!/bin/bash
# all gates on the head, one after another; log: gates.log. ONLY="name name" limits.
P=$B/wp-5619-probes; W=$B/worktrees/wp-5619; cd $W; L=$P/gates-bin.log; T=$B/target-wp-5619/debug
source $LEAD/scripts/kiln-env.sh $W >/dev/null 2>&1
say() { echo "$(date +%T) $*" >> $L; }
want() { [ -z "$ONLY" ] || [[ " $ONLY " == *" $1 "* ]]; }
c() { n=$1; shift; want $n || return; rm -f $P/g-$n.log; $P/cl.sh g-$n.log "$@" >/dev/null 2>&1; say "$n: cargo $* => $(grep '^rc=' $P/g-$n.log | tail -1); $(grep '^test result' $P/g-$n.log | sed 's/; 0 measured.*//' | tr '\n' ' ')"; }
x() { n=$1; shift; want $n || return; (nice "$@") > $P/g-$n.log 2>&1; r=$?; say "$n: rc=$r; $(tail -2 $P/g-$n.log | tr '\n' ' ' | cut -c1-400)"; }
say "head $(git rev-parse HEAD) dirty=$(git status --short | wc -l)"
c lints xtask ci --step lints
c xtask test -p xtask
c driver-lib test -p kiln_driver --lib
c sema-lib test -p kiln_sema --lib
c ast-lib test -p kiln_ast --lib
c oven-lib test -p kiln_oven --lib
c expansion_held test -p kiln_parse --test expansion_held
c orphan_exprs test -p kiln_parse --test orphan_exprs
c expr_extents test -p kiln_parse --test expr_extents
c stmt_extents test -p kiln_parse --test stmt_extents
c completeness test -p kiln_parse --test written_expr_completeness
c odr_uses test -p kiln_parse --test odr_uses
c retired_vars test -p kiln_driver --test retired_vars
c reachability test -p kiln_driver --test error_node_reachability
c ns_requal test -p kiln_driver --test ns_requal
c refs_carry test -p kiln_driver --test written_refs_carry
c pch_snapshot test -p kiln_driver --test pch_snapshot
[ -n "$ONLY" ] || { mkdir -p $P/bin-head; cp $T/kiln $T/kiln++ $P/bin-head/; cp $T/xtask $P/bin-head/; say "binary $(sha256sum $P/bin-head/kiln++ | cut -c1-16)"; }
K=$P/bin-head/kiln++; X=$P/bin-head/xtask; M=$B/bin/main-15068a2d8/kiln++
x steps $P/head/steps.sh $M $K
x dumps $P/head/dumps.sh $M $K
x ir $P/head/ir.sh $M $K
x ir-cmp env "PAT=operator(<=>|==).*default" $P/head/ir.sh $M $K
x held22 python3 $P/head/held.py $K 22
x held19 python3 $P/head/held.py $K 19
G="env KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1"
x refs $G $X test --compiler $K tests/conformance/written_refs
x refs-bmi1 $G $X test --compiler $K --bmi-kind 1 tests/conformance/written_refs
x refs-bmi2 $G $X test --compiler $K --bmi-kind 2 tests/conformance/written_refs
x keys env KILN_CXX19_KILN=$K $G $X test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance/written_refs
x corpus $G $X test --compiler $K
say done
