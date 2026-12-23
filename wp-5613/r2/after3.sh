#!/bin/bash
# after3.sh: release build of the committed head -> r2/final3, the old-PCH programs and the attack script on it, then the gates
cd $B/worktrees/wp-5613; source $LEAD/scripts/kiln-env.sh $PWD >/dev/null; R=$B/wp-5613-probes/r2; echo $$ > $R/after3.pid
H=$(git rev-parse HEAD); [ -z "$(git status --porcelain)" ] || { echo dirty; exit 1; }
$LEAD/scripts/cargo-lane.sh build --release -p kiln_driver --bin kiln > $R/rel3.log 2>&1 || { echo build failed; exit 1; }
mkdir -p $R/final3; cp -p target/release/kiln $R/final3/kiln++ 2>/dev/null || cp -p $B/target-wp-5613/release/kiln $R/final3/kiln++; echo $H > $R/final3/commit; echo built $H $(sha256sum $R/final3/kiln++ | cut -c1-64)
cp -p $R/old/bin/head $R/old/bin/head-79583a38b; cp -p $R/final3/kiln++ $R/old/bin/head
setsid nohup bash $B/wp-5613-probes/gates.sh > $B/wp-5613-probes/gates/log 2>&1 &
bash $R/lead-attack.sh $R/final3/kiln++
cd $R/old; python3 old.py head m15 m30 > old3.log 2>&1; echo OLDDONE
