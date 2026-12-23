#!/bin/bash
# rel.sh: release build of the worktree's HEAD into its own target dir (own cargo call beside gates.sh) -> bin-rel
P=$B/wp-5656-probes
source $LEAD/scripts/kiln-env.sh $B/wp-5656-rel >/dev/null; cd $B/worktrees/wp-5656
echo "$CARGO_TARGET_DIR" > $P/rel-build.log
$LEAD/scripts/cargo-lane.sh build --release -p kiln_driver --bins >> $P/rel-build.log 2>&1; r=$?
[ $r = 0 ] && mkdir -p $P/bin-rel && cp $CARGO_TARGET_DIR/release/kiln $CARGO_TARGET_DIR/release/kiln++ $P/bin-rel/; echo "rc=$r" >> $P/rel-build.log
