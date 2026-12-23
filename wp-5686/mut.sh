#!/bin/bash
P=$B/wp-5686-probes; W=$B/worktrees/wp-5685-mut
until [ -x $P/h1/kiln++ ]; do sleep 5; done
cd $W; [ -z "$(git status --short)" ] || { echo dirty; exit 1; }
python3 $P/mut.py $W || exit 1
source $LEAD/scripts/kiln-env.sh $W >/dev/null
$LEAD/scripts/cargo-lane.sh test -p kiln_driver --test constraint_accounts --no-run > $P/mut-build.log 2>&1 || { echo build failed; grep -A9 '^error' $P/mut-build.log; exit 1; }
T=$(ls -t $B/target-wp-5685-mut/debug/deps/constraint_accounts-* | grep -v '\.' | head -1)
cd crates/kiln_driver
for m in none nongeneric conversion pattern guard parm described partial concept var varspec outer equality verify; do
 KILN_MUT=$m $T > $P/mut-$m.log 2>&1; echo "$m: $(grep '^test result' $P/mut-$m.log | cut -d. -f2 | cut -c1-40) | $(grep -E '^test .*FAILED' $P/mut-$m.log | awk '{print $2}' | tr '\n' ' ')"
done
