# STATE WP-5656 (2026-12-23, after WP-5599 came back from review)
Branch ext/wp-5656 on 1ec210356, clean, not pushed: 2b067c566 (fix, 16 tests) -> 415c9885a (test, text) -> d5e3f994c (lints split only).
NEXT: the launcher sends WP-5599's r2 sha. Then:
Split compared: 0 differences (REPORT.md). No process of this package runs.
1. `git merge <sha>` (plain merge commit; no rebase, no amend). Conflicts possible in eval_ctx.rs users: rtti.rs, templ/class.rs, templ/subst/shared.rs, spec/sema.md 5.1.
2. Rebuild release (rel2.sh pattern, NEW output dir bin-rel3), run f1/f1.py, f1/f2.py (go.sh, go2.sh: change bin-rel2 and base), sum.py, mine.py.
3. MUST be right after the merge (f1/tests/, drafts with clang's answers, 19 == 22):
   - typeid-nested-constant-expression.cpp: 9 errors (d5e3f994c gives 4: decltype/noexcept of a cast to a bound, lambda parameter missing)
   - typeid-nested-constant-expression-capture.cpp: passes (d5e3f994c fails 4 closure sizes)
   - typeid-nested-unevaluated.cpp: passes (d5e3f994c instantiates vr<int> at a requires-clause; the constraint must wait: F1 ruling (B), the condition must also cover name_in_evaluated_typeid)
   - typeid-operand-callees.cpp: passes already (F4 / F5 forms in an evaluated operand)
   Move them to tests/conformance/expr.typeid/ (capture one to expr.prim.lambda.capture/).
4. Gates once on the merge: fmt, changelog, lints, xtask, sema-lib, driver-lib, written_refs_carry, pch_snapshot, modules_bmi, kiln_entry_cost, conformance 22/19, written_refs both clangs + --bmi-kind 1/2, keys sweep, kiln_parse LAST (gates3.sh holds the list; conf2.sh uses bin-rel2).
5. Rerun against the new base: difftest.py (all modes, level 22; not tests/stress/linkage-pack-dag-36x17*), 500 pairs, cond_a, matrix, all headers, cost. Fill @@NFILES@@ @@LATE@@ @@HEAD@@ @@NESTED@@ in pr-body.md and @@CORPUSR@@ @@GATESR@@ in REPORT.md; the numbers there are of 2b067c566/415c9885a on the OLD base.
Not a difference to fix: clang 19/22 instantiate `sizeof(int{(true || &typeid(vr<int>) != nullptr)})` in an instantiated template but not at namespace scope; kiln in neither.
Cleanup at the end: $B/wp-5656-rel (symlink), $B/target-wp-5656-rel.
f2 rows (callees): the only `typeid` rows that differ while the twin without `typeid` agrees with clang: F5 (`typeid(ng(int{va(f<int>)}))`, non-polymorphic operand, not instantiated on main/base/head), `&M::m<int>` as an ellipsis argument in an evaluated operand (kiln, main, base instantiate; clang does not, g++ 16.1 does), `noexcept(typeid)` (WP-5675), and the list row above.
