source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5606 >/dev/null 2>&1
cd $B/worktrees/wp-5606; KILN_ORACLE=22 $B/wp-5606-probes/bin/xtask test --compiler $B/bin/main-15068a2d8/kiln++ --filter lto-two-tu tests/conformance/lex.phases 2>&1 | grep -E "^FAIL|test result|error" | cut -c1-250
