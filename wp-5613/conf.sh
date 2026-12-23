source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613; P=$B/wp-5613-probes; X=$P/bin/xtask; K=$P/r2/final/kiln++; D=tests/conformance/written_refs
ulimit -c 0
NEW="$D/partial-arg-closure-key-name.cpp $D/partial-arg-offsetof.cpp $D/partial-arg-reflect-name.cpp $D/partial-arg-requires-unrowed-name.cpp $D/deduction-requires-unrowed-name.cpp $D/reflect-name-counts-once.cpp $D/completed-unrowed-name.cpp $D/failed-deduction-shared-key.cpp"
r() { n=$1; shift; "$@" > $P/gates/$n.log 2>&1; echo "$n rc=$? | $(grep -a 'test result' $P/gates/$n.log | tail -1)" >> $P/conf.sum; }
: > $P/conf.sum
r oracle22 $X test --compiler $K $D
r oracle19 env KILN_ORACLE=19 $X test --compiler $K $D
r bmi1 $X test --compiler $K --bmi-kind 1 $D
r bmi2 $X test --compiler $K --bmi-kind 2 $D
r new-clang22 $X test --compiler clang++-22 $NEW
r new-clang19 $X test --compiler clang++-19 $NEW
echo ALLDONE >> $P/conf.sum
