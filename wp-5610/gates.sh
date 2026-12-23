#!/bin/bash
# gates.sh: cargo gates of the head, one cargo call at a time
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610; cd $B/worktrees/wp-5610
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
L=$LEAD/scripts/cargo-lane.sh; o=$B/wp-5610-probes/out/gates; mkdir -p $o
echo "head $(git rev-parse HEAD) dirty $(git status --short | wc -l) $(date -u +%H:%M)" > $o/summary
g() { n=$1; shift; $L "$@" > $o/$n.log 2>&1; echo "$n rc=$? $(grep -aE '^test result' $o/$n.log | awk '{p+=$4;f+=$6;i+=$8} END{print NR" binaries, "p" passed, "f" failed, "i" ignored"}') $(date -u +%H:%M)" >> $o/summary; }
g sema-lib test -p kiln_sema --lib
g driver-lib test -p kiln_driver --lib
g carry test -p kiln_driver --test written_refs_carry
g pch_snapshot test -p kiln_driver --test pch_snapshot
g xtask test -p xtask
g front_end test -p kiln_driver --test front_end
g written_ref_keys test -p kiln_driver --test written_ref_keys
g modules_bmi test -p kiln_driver --test modules_bmi
g modules_image_using test -p kiln_driver --test modules_image_using
g pch_decls test -p kiln_driver --test pch_decls
g lints xtask ci --step lints
g parse test -p kiln_parse --no-fail-fast
echo done >> $o/summary
