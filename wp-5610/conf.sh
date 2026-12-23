#!/bin/bash
# conf.sh <kiln++>: whole conformance at both oracles, written_refs variants, the keys sweep
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610; cd $B/worktrees/wp-5610
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
X=$B/wp-5610-probes/bin/xtask; o=$B/wp-5610-probes/out/conf2; mkdir -p $o; K=$1; T=tests/conformance; rm -f $o/summary
r() { n=$1; shift; "$X" test "$@" > $o/$n.log 2>&1; echo "$n rc=$? $(grep -aE '^test result' $o/$n.log | tail -1)" >> $o/summary; }
r all22 --compiler $K --oracle clang++-22 $T; r all19 --compiler $K --oracle clang++-19 $T
r refs-k1 --compiler $K --bmi-kind 1 $T/written_refs; r refs-k2 --compiler $K --bmi-kind 2 $T/written_refs; r refs-img --compiler $K --bmi-kind 2 --bmi-image $T/written_refs
r mod-img --compiler $K --bmi-kind 2 --bmi-image --filter defaulted $T/module.interface; r pch --compiler $K --pch-diff snapshot --filter defaulted $T/cpp.include
export KILN_CXX19_KILN=$K; C=$LEAD/scripts/kiln-cxx19.sh
r refs19cxx --compiler $C $T/written_refs
r sweep --compiler $C --written-ref-keys-sweep $T
for c in 22 19; do for d in class.compare.secondary class.compare.default over.match.oper over.match.call; do r clang$c-$d --compiler clang++-$c $T/$d; done; done
echo "done $(git rev-parse HEAD) dirty $(git status --short | wc -l)" >> $o/summary
