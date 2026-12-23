source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613; P=$B/wp-5613-probes
export KILN_CXX19_KILN=$P/rbin/kiln++ 
KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1 $P/bin/xtask test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance/written_refs > $P/sweep19.log 2>&1; echo "rc=$?" >> $P/sweep19.log
$P/bin/xtask test --compiler $P/rbin/kiln++ --written-ref-keys-sweep tests/conformance/written_refs > $P/sweep22.log 2>&1; echo "rc=$?" >> $P/sweep22.log
