#!/bin/bash
# gates2.sh: after gates.sh's parse gate, lints and the gates the clippy edit of oper.rs touches, then the head's release binary bin/g3 and its checks
P=$B/wp-5610-probes; until grep -q '^done' $P/out/gates/summary; do sleep 3; done
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610; cd $B/worktrees/wp-5610
export KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 LD_LIBRARY_PATH=$B/gcc16/usr/local/lib64
L=$LEAD/scripts/cargo-lane.sh; o=$P/out/gates2; mkdir -p $o
echo "head $(git rev-parse HEAD) dirty $(git status --short | wc -l) $(date -u +%H:%M)" > $o/summary
g() { n=$1; shift; $L "$@" > $o/$n.log 2>&1; echo "$n rc=$? $(grep -aE '^test result' $o/$n.log | awk '{p+=$4;f+=$6;i+=$8} END{print NR" binaries, "p" passed, "f" failed, "i" ignored"}') $(date -u +%H:%M)" >> $o/summary; }
g lints xtask ci --step lints
g release build --release -p kiln_driver --bin kiln
mkdir -p $P/bin/g3 && cp $B/target-wp-5610/release/kiln $P/bin/g3/kiln && ln -sfn kiln $P/bin/g3/kiln++
g sema-lib test -p kiln_sema --lib
g carry test -p kiln_driver --test written_refs_carry
g pch_snapshot test -p kiln_driver --test pch_snapshot
g driver-lib test -p kiln_driver --lib
g front_end test -p kiln_driver --test front_end
echo done >> $o/summary
