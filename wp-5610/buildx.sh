source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610
cd $B/worktrees/wp-5610
until grep -q '^rc=' $B/wp-5610-probes/build-g1.log; do sleep 3; done
$LEAD/scripts/cargo-lane.sh build --release -p xtask && cp target/release/xtask $B/wp-5610-probes/bin/xtask 2>/dev/null || cp $B/target-wp-5610/release/xtask $B/wp-5610-probes/bin/xtask
echo rc=$?
