source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613
W=tests/conformance/written_refs
$LEAD/scripts/cargo-lane.sh xtask test --update $W/partial-arg-closure-key-name.cpp $W/partial-arg-offsetof.cpp $W/partial-arg-reflect-name.cpp $W/partial-arg-requires-unrowed-name.cpp $W/deduction-requires-unrowed-name.cpp > $B/wp-5613-probes/upd.log 2>&1
echo rc=$? >> $B/wp-5613-probes/upd.log; tail -25 $B/wp-5613-probes/upd.log
