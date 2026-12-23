while kill -0 3971489 2>/dev/null; do sleep 3; done
mkdir -p binF; cp $B/target-wp-5613/release/kiln binF/kiln++
W=$B/worktrees/wp-5613
for f in kiln_ast/src/lib.rs kiln_ast/src/dump/names.rs kiln_ast/src/written_refs_attempts.rs kiln_sema/src/written_keys.rs kiln_sema/src/templ/subst/exprs.rs kiln_sema/src/templ/subst/mod.rs; do cp clean/crates/$f $W/crates/$f; done
git -C $W grep -c krev crates; echo restored
./cg.sh t3.log test -p kiln_driver --test written_refs_partial_args
./cg.sh t4.log test -p kiln_sema --lib
