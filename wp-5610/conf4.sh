#!/bin/bash
# conf4.sh: conformance of the merge with bin/g4, both oracles, and the census
P=$B/wp-5610-probes; until grep -q '^bins ready' $P/out/gates4/summary 2>/dev/null; do sleep 3; done
grep -q '^release rc=0' $P/out/gates4/summary || { echo "no g4"; exit 1; }
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610; cd $B/worktrees/wp-5610
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
X=$P/bin/xtask4; K=$P/bin/g4/kiln++; o=$P/out/conf4; mkdir -p $o; T=tests/conformance; : > $o/summary
D="$(ls -d $T/class.compare $T/class.compare.* $T/class.eq $T/class.spaceship $T/class.rel $T/expr.spaceship $T/over.match.oper $T/written_refs 2>/dev/null)"; echo "dirs: "$D >> $o/summary
r() { n=$1; shift; "$X" test "$@" > $o/$n.log 2>&1; echo "$n rc=$? $(grep -aE '^test result' $o/$n.log | tail -1)" >> $o/summary; }
E1=$T/class.compare.secondary/template-ordinary-lookup-nonmember-eq-19.cpp
for l in 22 19; do r dirs$l --compiler $K --oracle clang++-$l $D; r clang$l --compiler clang++-$l $D; r eq19-$l --compiler $K --oracle clang++-$l $E1; r eq19-clang$l --compiler clang++-$l $E1
 r image$l --compiler $K --oracle clang++-$l --bmi-kind 2 --bmi-image --filter defaulted $T/module.interface; r pch$l --compiler $K --oracle clang++-$l --pch-diff snapshot --filter defaulted $T/cpp.include; done
for v in "k1 --bmi-kind 1" "k2 --bmi-kind 2" "img --bmi-kind 2 --bmi-image"; do set -- $v; n=$1; shift; r refs-$n --compiler $K "$@" $T/written_refs; done
export KILN_CXX19_KILN=$K; C=$LEAD/scripts/kiln-cxx19.sh
r refs19cxx --compiler $C $T/written_refs; r sweep --compiler $C --written-ref-keys-sweep $T
"$X" written-refs census --check --verify --suite conformance --compiler $K > $o/census.log 2>&1; echo "census rc=$? $(tail -1 $o/census.log | cut -c1-200)" >> $o/summary
r all22 --compiler $K --oracle clang++-22 $T; r all19 --compiler $K --oracle clang++-19 $T
echo "done $(git rev-parse HEAD)" >> $o/summary
