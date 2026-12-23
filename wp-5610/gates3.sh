#!/bin/bash
# gates3.sh: after the mutant build, the gates left on the final head (tests-only commits on top of 4dd23b1f7)
P=$B/wp-5610-probes; until grep -q '^rc=' $P/mut$B.log; do sleep 3; done
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610; cd $B/worktrees/wp-5610
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
L=$LEAD/scripts/cargo-lane.sh; o=$P/out/gates3; mkdir -p $o
echo "head $(git rev-parse HEAD) dirty $(git status --short | wc -l) $(date -u +%H:%M)" > $o/summary
g() { n=$1; shift; $L "$@" > $o/$n.log 2>&1; echo "$n rc=$? $(grep -aE '^test result' $o/$n.log | awk '{p+=$4;f+=$6;i+=$8} END{print NR" binaries, "p" passed, "f" failed, "i" ignored"}') $(date -u +%H:%M)" >> $o/summary; }
g fmt fmt --all --check
g pch_snapshot test -p kiln_driver --test pch_snapshot
g driver-lib test -p kiln_driver --lib
g front_end test -p kiln_driver --test front_end
g lints xtask ci --step lints
g xtask test -p xtask
g written_expr_completeness test -p kiln_parse --test written_expr_completeness
echo "done $(git rev-parse HEAD) dirty $(git status --short | wc -l)" >> $o/summary
