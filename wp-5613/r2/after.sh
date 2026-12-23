#!/bin/bash
# after the driver test: release build from the committed head -> r2/final, attack script, then chain
cd $B/worktrees/wp-5613; source $LEAD/scripts/kiln-env.sh $PWD >/dev/null
R=$B/wp-5613-probes/r2
while kill -0 $1 2>/dev/null; do sleep 3; done
H=$(git rev-parse HEAD); [ -z "$(git status --porcelain)" ] || { echo dirty; exit 1; }
$LEAD/scripts/cargo-lane.sh build --release -p kiln_driver --bin kiln > $R/rel.log 2>&1 || { echo build failed; exit 1; }
mkdir -p $R/final; cp -p $B/target-wp-5613/release/kiln $R/final/kiln++ && echo $H > $R/final/commit
echo built $H $(sha256sum $R/final/kiln++ | cut -c1-64)
bash $R/lead-attack.sh $R/final/kiln++
