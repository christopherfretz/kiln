#!/bin/bash
# gates4.sh: the gates on the merge with WP-5557's final head; builds bin/g4 (release)
P=$B/wp-5610-probes; source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610; cd $B/worktrees/wp-5610
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
L=$LEAD/scripts/cargo-lane.sh; o=$P/out/gates4; mkdir -p $o
echo "head $(git rev-parse HEAD) tracked-dirty $(git status --short -uno | wc -l) $(date -u +%H:%M)" > $o/summary
g() { n=$1; shift; $L "$@" > $o/$n.log 2>&1; echo "$n rc=$? $(grep -aE '^test result' $o/$n.log | awk '{p+=$4;f+=$6;i+=$8} END{print NR" binaries, "p" passed, "f" failed, "i" ignored"}') $(date -u +%H:%M)" >> $o/summary; }
g fmt fmt --all --check
g release build --release -p kiln_driver --bin kiln
mkdir -p $P/bin/g4 && cp $B/target-wp-5610/release/kiln $P/bin/g4/kiln && ln -sfn kiln $P/bin/g4/kiln++
g changelog xtask changelog --check
cp $B/target-wp-5610/debug/xtask $P/bin/xtask4
echo "bins ready" >> $o/summary
g sema-lib test -p kiln_sema --lib
g driver-lib test -p kiln_driver --lib
for t in image_defaulted_cmp written_refs_carry pch_snapshot written_ref_keys modules_bmi front_end; do g $t test -p kiln_driver --test $t; done
g written_expr_completeness test -p kiln_parse --test written_expr_completeness
g xtask test -p xtask
g lints xtask ci --step lints
echo "done $(git rev-parse HEAD) tracked-dirty $(git status --short -uno | wc -l)" >> $o/summary
