source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613; P=$B/wp-5613-probes
ulimit -c 0; export KILN_CXX19_KILN=$P/r2/final/kiln++ KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
nice -n 15 $P/bin/xtask test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance > $P/sweepfull.log 2>&1; echo "rc=$?" >> $P/sweepfull.log
