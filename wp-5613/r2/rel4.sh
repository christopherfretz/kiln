cd $B/worktrees/wp-5613; source $LEAD/scripts/kiln-env.sh $PWD >/dev/null; R=$B/wp-5613-probes/r2; echo $$ > $R/rel4.pid; rm -f $R/rel4.done
$LEAD/scripts/cargo-lane.sh build --release -p kiln_driver --bin kiln > $R/rel4.log 2>&1; rc=$?
mkdir -p $R/final4; [ $rc = 0 ] && cp -p $B/target-wp-5613/release/kiln $R/final4/kiln++; echo rc=$rc > $R/rel4.done
