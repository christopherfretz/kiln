source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5610
cd $B/worktrees/wp-5610; L=$LEAD/scripts/cargo-lane.sh
$L fmt --all -- --check; echo fmt=$?
$L build --release -p kiln_driver --bin kiln && mkdir -p $B/wp-5610-probes/bin/g2 && cp $B/target-wp-5610/release/kiln $B/wp-5610-probes/bin/g2/kiln && ln -sfn kiln $B/wp-5610-probes/bin/g2/kiln++
echo rc=$?
