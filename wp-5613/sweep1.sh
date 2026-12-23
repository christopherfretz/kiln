source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613; P=$B/wp-5613-probes
export KILN_CXX19_KILN=$P/rbin/kiln++ KILN_GCC=$B/gcc16/usr/local/bin/g++ KILN_REQUIRE_GCC=1
for t in partial-arg-closure-key-name partial-arg-offsetof partial-arg-reflect-name partial-arg-requires-unrowed-name deduction-requires-unrowed-name subst-partial-requires-false; do echo "$t $($P/bin/xtask test --compiler $LEAD/scripts/kiln-cxx19.sh --written-ref-keys-sweep tests/conformance/written_refs/$t.cpp 2>&1 | grep 'census (files')"; done
