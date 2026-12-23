# WP-5613 PARKED 2026-12-23 (read this first; older entries below)
Branch ext/wp-5613, HEAD b2fd1d8b6 (WIP, NOT pushed) on 8253d7cdd (pushed, land run RED: written_refs_carry, keys_leave_the_corpus_dump_unchanged). Nothing of mine is running. Commits must not leave before `written_refs_carry` is green on them.

## Cause 1: gap in the test's rule (fixed in the WIP commit)
Keys off: `spec-miss  51:29 spec=M::in@51:29 frame=keyless-frame`. Keys on: `key=partial:M<S>::in@51:29<S, void> unaccounted-misses=1` and `<int, void>` the same. The rule compared owner and key name as text. `member_partial_arguments` now serves both rules; five negative cases in `keys_can_cover_only_a_matching_miss`. Same pair on main 301d44dbb: r2/carry/main_member.cpp. Reviewed and approved by the parent.

## Cause 2: a real gap in the product (trial fix in the WIP commit, NOT measured)
`miss_attempt_key` (crates/kiln_sema/src/templ/subst/mod.rs) acted only inside a key scope; those exist only with keys on. So a FAILED attempt on `^^T::size` said nothing with keys off. Trial: else-branch `note_attempted_written_miss(at)` (both modes when no key scope takes it, so also with keys on inside a requirement: check that this adds no wrong charge there).
Ruling: keys off must not stay silent; no exception in the test for it.
The two callers in exprs.rs (CXXReflectExpr arm): 1402 `miss_attempt_key` = the name failed (silent with keys off); 1411 `note_reflected_name_miss` = the name resolved (has its line with keys off for a deduction or an instantiation; for a completed partial at the partial's template-id).
Lines BEFORE the trial fix (build r2/final3 = 8253d7cdd), programs r2/carry/*.cpp:
| program | keys off | keys on |
|---|---|---|
| f1 `f(decltype((void)^^T::size) *)`, T=int | nothing | key f failed unaccounted=1 |
| f2 the same in an alias | nothing | key f failed unaccounted=0 cert=1 (main too): the whole dump has no key of the alias and no miss, so a cert=1 key says nothing of the name that failed: probably a third gap, not examined |
| f3 closure in an alias (the test's case) | nothing | spec-miss 4:76 spec=f@5:34 discarded-no-key, no key (WP-5696) |
| f4 closure in the signature | nothing | spec-miss 4:81 spec=f@4:34 discarded-no-key |
| f5 completed alias `al<S>` | 4:76, 4:96 spec=al instantiation | the same, key alias unaccounted=1 |
| f6 closure, `dv<T>().size` | 4:71, 4:79 spec=f discarded-no-key | the same (main too) |
| f7 closure, `p->~nope()` | 4:75 (lambda), 4:94, 4:95 spec=f | 4:94, 4:95 and a deduce key of the lambda rows=1 unaccounted=2 |
| g1 `requires { ^^T::size; }` fails | nothing | key f failed unaccounted=1 |
| g2 `requires { ..~nope(); }` fails | 3:55, 3:64, 3:67 spec=f | 3:64 and key f rows=2 unaccounted=2 failed |
| g3 `dv<T>().~nope()` | 3:45, 3:54 spec=f | key f rows=2 unaccounted=0 failed |
| g4 requirement, both succeed or fail, call completes | 3:60 spec=f<S> instantiation, 3:60 spec=f keyless-frame | 3:60 both instantiation |
| g5 resolved in a requirement, then T::type fails | 3:60 spec=f keyless-frame, 3:90 discarded-no-key | 3:60 instantiation, key f rows=1 unaccounted=1 failed |
| g6 resolved, then T::type fails | 3:56 keyless-frame, 3:77 discarded-no-key | 3:56 instantiation, key f rows=1 unaccounted=1 failed |
| g7 partial with `requires { ^^T::size; }` | nothing | partial R<S> unaccounted=1 and R<int> unaccounted=1 failed |
| g8 partial, requirement completes past `~nope` | nothing | nothing (main too) |
g7 with keys off is silent also for the COMPLETED match R<S>; the trial does not touch that path (note_reflected_name_miss -> partial_occurrence_miss wants PartialSpecDeduction as the last frame). Decide whether it belongs to the same rule.
Main says nothing for f1, f3, f4, g1 in both modes: no regression against main.

## The test's rule (ruling by the parent, BINDING)
It may accept only: a `discarded-no-key` line that is gone with keys on, when a FAILED key of the SAME template counts a miss for the SAME attempt; the number of misses must agree. A key does not say which name its miss was: `unaccounted-misses` has no position, and a poisoned key counts 1 for several names in requirements. Before the rule changes, show the parent (a) the lines of both modes on the trial build for the programs above and for every existing file that changes, (b) the spec sentence: spec/ast.md 18.14.8 allows a miss on the key for a partial match and gives no position; it says nothing about a deduction. The sentence goes to the coordinator FIRST.

## Differences listed so far
r2/carry/onoff.py compares keys off with keys on and lists every difference. On r2/final3, 614 files of written_refs: only partial-arg-reflect-name.cpp (P 16:27 and M::in 51:29 accounted; f 43:57 only with keys on = cause 2). All other lines keys off alone has are covered by a keyed row. No third difference on that build. Not run on the trial. `token-less` lines there are allowed (the test strips them).

## IR comparison, done again at C++26
r2/ircmp7.py, r2/off7.out/.sum: main 15068a2d8 against r2/final3 (8253d7cdd), the test's own std (none: C++26) and arguments, levels 22 and 19, x86_64 and aarch64 targets: 1154 files, 4616 pairs. 4576 equal; 36 only a path of kiln's headers, or commit and random names in a crash report (ice-parse); 4 (expr.reflect/debuginfo-run, meta.reflection.define.aggregate/define-debuginfo-run, x86_64) only the checkout path in a DIFile. 2192 equal pairs stop with the same error. 2 listed files are new tests, not in main's tree. The older off6 already used C++26 too, but left out %{gcc_toolchain}. The PR body still has the OLD numbers (4628, "all but the four of ice-parse", which is false: 8 differed): replace.

## Gates on 8253d7cdd (stopped)
kiln_driver, kiln_entry_cost, kiln_parse: all binaries finished, one failure (cause 1/2). xtask did NOT finish. 223 result lines, 5913 passed, 1 failed (gates/driver-parse-xtask-cost.log). lints passed on that text before the commit. Not run: goldens 22/19, census, kiln_sema --lib. entry_cost digests: unchanged (the gate passed). kiln_entry_cost and kiln_parse must be repeated now: kiln_sema changes.

## Next step
1. `bash $B/wp-5613-probes/r2/rel4.sh` (release build of the worktree -> r2/final4/kiln++, result in r2/rel4.done).
2. In r2/carry: `python3 onoff.py ../final4/kiln++ onoff.f4.wr tests/conformance/written_refs`, the same for tests/conformance/expr.reflect and temp.constr.atomic, and the 15 programs f*.cpp g*.cpp in both modes, against r2/final3.
3. Show lines, spec sentence, time to the parent. Then the test's rule and a test that fails without the fix (keys off, f1 and f3 shapes).
4. `cargo-lane.sh test -p kiln_driver --test written_refs_carry`, before any sha leaves.
5. Repeat on the new build: corpus dump comparison (r2/chain.sh, ~2 h beside others), generated programs, keys sweep (sweepfull.sh, 26 min; KILN_CXX19_KILN there points to r2/final), lead-attack.sh, r2/old/old.py, then gates.sh (kiln_driver alone took about 75 min on the busy machine).
6. PR body pr-body.new.md: marks DIGEST, GATES open; IR numbers; "do not depend on the keys" must be true or go; 79583a38b is then no longer the last commit that changes the compiler; a line on the red land run.

## Files
Keep: STATE.md, REPORT.md, pr-body.new.md, *.sh, *.py, gates/, r2/ without the old builds. Can go: $B/target-wp-5613 (51 GiB), units/, c22-new/, rbin/, r2/bin{A,B,C,D,E,F}, r2/final-a4214956a, r2/ddT, r2/ddR1, r2/ddE2. Scripts need r2/final, r2/final3, r2/maintree, r2/old, r2/ddFinal, bin/ and $B/bin/main-*.

---- older entries ----
# WP-5613 state, written for someone with no memory of it
Worktree $B/worktrees/wp-5613, branch ext/wp-5613, HEAD = main 15068a2d8. NOTHING IS COMMITTED (goldens and gates are missing).
Rules: $B/subagent-briefs/common.md. Brief: wp-5613.md there. Cargo only as scripts/cargo-lane.sh <args>, one call at a time. Don't push.

## The three failures. NONE occurs without a tooling flag (r.sh, both levels). They share no cause. No verdict changes, so no GO is needed.
1. Stack overflow, needs keys AND dump (not keys alone, as first reported). A cycle, not deep recursion. crates/kiln_ast/src/dump/names.rs
   write_key_scope: closure in a partial's argument -> its owner is the partial -> prints the partial's arguments -> the closure again.
   MAX_DEPTH restarts in each write_key_name; the frame chain that should have stopped it held functions only.
   CONFIRMED: gdb backtrace (period 13 frames) and the fix.
2. offsetof, needs the dump. The record was wrong, the check right: the check that a partial is more specialized than its primary substitutes
   the arguments with an empty instantiation stack, so act_on_builtin_offsetof recorded the member name a second time.
   CONFIRMED: dump shows the entry twice on the baseline and once with the fix.
3. ^^T::size, needs keys and dump. The name has no entry in the table, so the site poisons the partial's key scope: no key, and a miss at the partial's own name,
   which check 3 (written_refs.rs verify_partial_match_miss_consistency) reads as one of a completed match. Poison after any recorded lookup trips a second
   check, "buffered evidence but committed no key" (src/evid.cpp; also `dv<T *>()->T::nope::~nope()` in a requires). CONFIRMED by probes and the fix.

## Uncommitted files (uncommitted.diff = the tracked ones). The compiler sources compile: build2.log rc=0; that binary is bin/kiln++ (debug)
- kiln_ast/src/dump/names.rs, dump/mod.rs: SubstNameFrame chain also holds the owner whose arguments are printed; inner mention = `<(enclosing arguments)>`.
- kiln_sema/src/gnu.rs: rebuild_builtin_offsetof (records nothing), called by templ/subst/exprs.rs; act_on_builtin_offsetof stays for the parser.
- kiln_sema/src/templ/subst/exprs.rs (CXXReflectExpr arm) + subst/mod.rs (miss_attempt_key): a failed reflected name counts a miss in an attempt and poisons only in
  a requirement; a name that resolves counts a miss too (its key said unaccounted=0 cert=1 with no record of what `size` named).
- kiln_sema/src/written_keys.rs close_partial_match_key: a REJECTED poisoned match commits its Failed key with one miss; a completed one still commits none (WP-4254).
- spec/ast.md 18.4, 18.9.4, 18.14.2, 18.14.3, 18.14.6, 18.14.12; changelog.d/wp-5613.md.
- crates/kiln_driver/tests/written_refs_partial_args.rs: NOT COMPILED YET. Pinned rows were copied from bin/kiln++ output, --target=aarch64, 22 and 19.
- tests/conformance/written_refs/partial-arg-{closure-key-name,offsetof,reflect-name,requires-unrowed-name}.cpp: the .refs goldens DO NOT EXIST yet.

## Tried, did not work
- Giving the poison the failing name's location (threading-v1.diff): touched many callers WP-5603 edits and broke t18/t20 (nb2): evidence, then poison.
- Counting a miss for every poisoned partial match: also changed subst-partial-requires-false.cpp and -reflect.cpp goldens (completed matches). Narrowed to rejected ones.

## Results with bin/kiln++
- fixed.txt: the three programs + evid, 4 modes, 2 levels: all rc=0. Neighbours: gen*.py -> nb, nb2..nb5; runs base*.txt / new*.txt: no crash, no failed check,
  exit codes with records off equal to the baseline. Exception: nb4 (cv5t, mb1t, pd2t): FUNCTION DEDUCTION has the same lost-key fault, on the baseline too; not fixed.
  Lambdas nested 20 and 120 deep in a partial's argument: rc=0.
- carry/: text = PCH = module table for the 3 driver-test programs, 2 levels, keys off/on (12 of 12, shell run, not the cargo test).
- IR + diagnostics, records off (ircmp.sh, 1157 files x 2 levels x 2 targets, ir.txt): 4592 same, 36 DIFF in 13 files. ice-parse.cpp varies between two baseline runs.
  Eleven of the others are "same" in ir2.txt once the resource directory path in diagnostics is normalised (ircmp2.sh). OPEN:
  class.member.lookup/using-virtual-lattice-depth20.cpp: baseline release rc=0 in 11 s, the debug build ran over 2 min when stopped; not compared. Use a release build for it.
  Of the 1157 files, 343 exit 0 at x86_64/22 on the baseline; the rest compare diagnostics only.
- g-wr.log: written_refs conformance on the WIDER, abandoned variant: 681 passed, 2 failed, 4 errors (missing goldens). NOT rerun on the final code.
- clang++-22 and -19 accept the closure, offsetof and requires tests (-fsyntax-only). NO gate of the list has been run on the final code.

## Next step
1. `cargo-lane.sh xtask test --update tests/conformance/written_refs/partial-arg` (was queued, never started), read the 4 .refs, then run `bash gates.sh` in the background
   (serial; gates/summary). It should leave subst-partial-requires-false*.refs unchanged; if not, look at close_partial_match_key.
2. Keys sweep over written_refs (also with scripts/kiln-cxx19.sh, KILN_GCC, KILN_REQUIRE_GCC=1); add [aarch64] ceilings for the new tests in
   tests/written_refs_census/keys-sweep-per-test.txt if reported (dumps show unplaced reason=unrecorded-selection).
3. Lattice comparison above. Finish REPORT.md. Write pr-body.md. Commit (trailer in common.md). Return the head sha.
REPORT.md: sections 1 and 2 are written (programs, commands, baseline output, causes), before the fix was narrowed: cause 3's "Fix" sentence must say REJECTED match.
  Missing: neighbours, IR result, carry, findings below. The short report has not been sent to the coordinator.

## To report / open questions
- Rejects-valid with records OFF, separate bug, both levels: src/ord.cpp (two partials with equivalent offsetof arguments: "ambiguous"; clang 22, 19, g++ 14 accept) and
  src/redecl_offsetof.cpp (two equivalent declarations: ambiguous call). Not fixed: it would change verdicts.
- Function deduction's lost key (nb4). Fix it here or as a follow-up? Unit tests in written_keys.rs pin that a poisoned deduction commits no key.
- GCC 16.1 matches the partial for `^^typename T::type` with T=int (src/gccref.cpp); kiln rejects the match, by [temp.deduct.general]/8.
- Overlap with WP-5603 (its uncommitted diff): templ/subst/exprs.rs, templ/subst/mod.rs, spec/ast.md. This package does not touch order.rs or written_refs_oper.rs.

## RESUMED 2026-12-23 (second agent)
- RULING applied: nb4 cv5t/mb1t/pd2t make kiln stop (rc=1, internal check, baseline too), so function deduction's lost key IS fixed here: finish_deduction_key in
  written_keys.rs turns the poison into one miss and commits. New test deduction-requires-unrowed-name.cpp (fails on the baseline at 22 and 19), new unit test
  a_failed_poisoned_deduction_commits_a_miss; spec 18.9.4/18.14.3/18.14.12 and changelog extended.
- `xtask test` takes full file paths, not a prefix: use upd.sh (goldens) and gates.sh (corrected).
- Order now: upd.sh -> read .refs -> commit -> rerun nb*, change list (two all-headers units, corpus), gates.sh, sweep, lattice, REPORT, pr-body.
- goldens read and correct; compiler + conformance commit made; driver test extended (4 tests), next: compile it (cargo-lane test -p kiln_driver --test written_refs_partial_args), release build, chg.sh <kiln++> new, gates.sh
- commit 18468ec7d = compiler + conformance. Driver test: 4th test (deduction) differed text vs PCH only in `discarded-only=` lines: documented, spec 18.14.14,
  same on main for an ordinary failed deduction (pchd/cmp.sh). Test now filters them. Rerun it, commit it. rel.log = release build for chg.sh.
- DONE on release binary rbin/kiln++ (commit 18468ec7d = all product code): neighbours (fin.sum: no crash/failed check, exit codes = records off = baseline; deep20/60/120 ok via r.sh);
  change list NONE: 12 all-headers configs, corpus 10554 (22 x86_64), written_refs 681 (19 x86_64; 22 aarch64) byte-identical (chg-new.txt, units-cmp.txt); lattice same (lattice.txt).
  Running: ircmp over irlist with rbin (ir3.txt, ir3.sum); background job: driver test -> its commit -> gates.sh (gates/summary).
- Left after that: keys sweep (written_refs, kiln-cxx19.sh), aarch64 ceilings, pr-body.md, REPORT tail.
- driver test committed
- ceilings committed; sweepfull.sh running (sweepfull.log); gates.sh running
- FINISHED: head 0be8cafb80ce930a750830259c73896f464d0aa4 (3 commits on main 15068a2d8, not pushed). All gates green (gates/summary, conf.sum, sweepfull.log). pr-body.md and REPORT.md complete.
  Next: review, push, head message to the coordinator.

## ROUND 2 (2026-12-23 08:26 on): rework after review; findings at the end of the brief. Probes in r2/. Fix F1-F5, F11, F12 on 0be8cafb8, plain commits.
- r2: main = $B/bin/main-15068a2d8 for corpus diff, census and matrix (F1-F5 programs on both mains). F2 fix: every arm of write_key_scope framed; F1 fix: closure ordinal over (template, canonical args) of the owner; F3: completed Alias/DefaultArg/NttpType poison -> miss + key. Edits in the tree, uncommitted; release build log r2/b1.log; matrix r2/gen_matrix.py + run_matrix.py
- r2 coordinator points on F1 (12-23 08:40): (1) successful keys must not move because of an earlier failed attempt: number the SURVIVING declaration's closures first, discarded ones after; prove with fail-then-succeed programs (with/without the failing call); say instability of failed numbers in spec + PR body. (2) two sentences why number, not one key. (3) same numbers in text / PCH (failure in prefix, second call after) / module: driver test with f-twice split over the boundary. If the number is wrong: ask before changing direction.
- RULED (binding, end of the brief): NO attempt number. Equal failed attempts share ONE key: closure identity = owner template + canonical args + lexical ordinal; second commit a no-op with a debug assertion of equal content. Report cases where content differs; no fallback to a counter.
- 08:45 corpus diff must use C++26 default (no //@ std line); dd.py goes through xtask so OK; reference script $B/wp-5610-probes/dumpall.py. Counter in diag_names.rs reverted; m1.txt = r1 head on matrix twice programs.
- 09:00 F1 shared key implemented: crates/kiln_ast/src/written_refs_attempts.rs (closures of a repeated failed deduction -> first attempt's; table settles identities, sema settle_attempt_scope on close). F4: KeyScope.name_misses (count once; none when the scope has another miss). Release build r2/b3.log running. Probe programs r2/{fts,ftf,ftfo,two,expl}. Then: r2.sh all, matrix, unit tests update, F2 arms generator, F11, corpus diff, census.
- 09:21 parent agreed: `diverged` rule for shared key; pin 3 forms (fail/pass, fail/other, fail/equal) text=PCH=module incl. split. alias/default-arg closure numbers stay (known gap on main). In-tree so far: driver tests (share, args, complete, diverged, places generator), conformance: reflect-name-counts-once, completed-unrowed-name, failed-deduction-shared-key (new, no .refs yet), partial-arg-closure-key-name / partial-arg-reflect-name extended (.refs stale). spec + changelog edited. Sets: matrix/ (1512), arms/ (906, gen_arms.py), places/ (45). binC = build before fresh-parameter fix. Pre-existing on main (report): pre/x1e (alias of lambda with default arg, "recording suspended"), arms/E-fn-tthead-name ("selection attempt link"), L-conc-noexc ("still value-dependent" internal error, no flags).
- 09:27 coordinator addition (both overflow programs of $B/wp-5677-probes/places): covered by the frame rule, binC rc 0 at 22/19 with either flag and both. New driver test a_closure_call_in_a_template_head_has_a_finite_name; diverged test got adl, adl-other, adl-equal cases and the non-closure twin h. arms/ regenerated: 1170 programs (con = constrained inner closure, part-value, vpart-value). b7.log = release build of current source, then t1.log = driver test written_refs_partial_args.
- 09:50 TEMPORARY `krev` switches are in the worktree (env KREV=<letters>, kiln_ast::krev). Clean files are under r2/clean/ (same relative paths) + full.patch: COPY THEM BACK before committing (then `git grep krev` must be empty). Letters: a/b/A/B/p/P/q frame per scope kind; 1 closure map; r fresh head parameter; s read-before-place; 3 F3; 4 F4 count; c partial poison miss; d miss at name; e still dependent; g pack-probe guard; h poison in scope_invalid; n first attempt without rows reads the extent bit (new: once = three calls for `lost`).
- binD (09:20 source): matrix 1512 programs / 12096 runs, 0 reported; arms 1170: only failures main has too (alias "recording suspended", "selection attempt link", "still value-dependent").
- 10:05 krev switches REMOVED from the worktree (source is the final one). binE = release build WITH switches; KREV=n on it = the final behaviour (clause n was a wrong idea and is gone: the first failed attempt of `f` commits no key because it made a closure, deduce_call.rs `stable`; the repeat commits a thin one; main does the same: known gap). krev-*.rs in r2/ = switched sources. rev.sh = revert runner (needs n in every KREV).
- 10:10 coordinator rulings: known gap (an attempt that makes a closure commits no key; key existence depends on number of calls) = WP-5696, pin 1/2/3 calls in tests with that number. shared-with-main: 1/1b = WP-5666, 2 = WP-5698 (overflow gone, check failure remains), 3 = WP-5697. alias/default numbering = WP-5677. Name all in the PR body. adl-second / adl-fits added to the diverged driver test (parent's adl2).
- 10:20 driver test found one more collision: closure in an ATTRIBUTE of a lambda's parameter in a signature, calls No, S, No (r2/t2/d6.cpp): the parameter has no function yet when the closure is made -> closure_attempt fixed (`unfinished`). dumpall PCH comparison in the driver test now strips discarded-only on both sides.
- 10:35 krev switches are BACK in the worktree for the build b9 (-> binF); q10.sh copies binF then MUST restore r2/clean before t3
- 10:30 binF = release with switches (KREV= default is the final behaviour); worktree source is CLEAN again (check: grep -rl krev crates). Reverts, conformance tests: p,q,1,r,3,4,c,d,e each fail one; u fails places p11-1 (driver test); a,b,A,B,P alone show nothing because the frame rule is ONE clause: all off (abABpPq) = 26 of 50 heads/places programs overflow; s: no effect (order only); g: comment; h: unit test a_failed_poisoned_deduction_commits_a_miss (to be confirmed by a manual revert). between/ set (504, other argument between two equal calls): 0 reported on binE.
- 10:35 q11.sh: temporary revert of h (poisoned in scope_invalid, written_keys.rs) for h.log, then restores from r2/clean, then t5 = driver test
- 10:50 BINDING before head: cause of the new `spec-miss frame=instantiation` lines (reflect operands): decide new-right vs regression; list per test; one example worked; check with $B/wp-5619-probes/bin-final/kiln++ whether it prints them (don't merge). Any key that gets worse (unaccounted up, cert down, rows down) -> tell parent AT ONCE. Classify the whole diff: kind,count,cause,example. t2/d6.cpp becomes a test. Level-19 void defect = WP-5700: name it in the driver test where the program was reworded.
- 11:00 PR body must say: the success branch of CXXReflectExpr was in 0be8cafb8 (note_written_spec_miss(at,true)); round 2 changes only how a KEY counts it. Put a one-line example of main's wrong cert=1 of partial:P<S,void> (r2/t2/w/refl.cpp). OWED before head: rest of corpus + the 2 temp.constr.atomic tests; the 42 lines in template-id-signature-defs.h checked (missck.py); any changed key -> parent at once; census; 16 tests on WP-5619's build (r2/dd5619).
- failed-deduction-shared-key.cpp has the attribute program (attr); fails with KREV=u. shared-with-main/5: clang 22 ignores a failing param attribute, kiln 22 fails the deduction (main too): report.
- 10:42 dd5619 done: WP-5619 build == main on the 16 tests (64 comparisons, 0 different): lines do not depend on it. missck.py now reads headers: ddE2 106 new lines (42 in template-id-signature-defs.h), all in a ^^ operand, no row at the name, 0 lost.
- sema --lib had 2 failures in TESTS (not compiler): fixed in written_keys.rs tests (note_missing_root; unaccounted assertion dropped since the TU has no region). RERUN sema --lib. h revert confirmed: a_failed_poisoned_deduction_commits_a_miss fails (memoized) (h.log).
- Running: t5 (driver test, q11), ddT (r2/sw.sh, 6424 comparisons), census1.log (binF, check). Then: sema --lib, commit (tests+census in one), release build -> r2/final/kiln++, send path+sha, matrices/corpus/gates.
- HEAD cand: a4214956a875a0d1e5b1a577829450975bc9fddd, census recorded and attributed (r2/attr.txt; r2/cens.sh, attr.py); sema lib 253 pass, driver partial_args 11 pass
- RULE BROKEN 10:50: one pattern kill (pgrep 'sh sw.sh'); only my r2/sw.sh has that name in the container. Use sweep pid files.
- 10:58 temp.constr.atomic p2-dependent-reflection-identity{,-neg}: 2 new spec-miss lines each, no key changed (r2/ddA). Final runs: r2/final1.sh (sets, conf), r2/final2.sh (corpus diff, order.txt), gates.sh, sweepfull.sh. attr.py/attr.txt = census reasons.
- 11:00 FINAL build r2/final/kiln++ of a4214956a (sha256 17199cc8...). Running: r2/chain.sh (chain.pid: final1, corpus ddFinal, sweepfull), gates.sh (gates/pid; summary). PR text pr-body.new.md + r2/census-table.md (reasons verified) - fill the @@..@@ marks.
- 11:15 gate driver-lib FAILED on a4214956a: format_record (a new Sema field changes the hash even when transient). Fix, uncommitted: forming_signatures moved into KeyScopes, snap.rs/lib.rs back to main. NEXT: format_record green -> commit -> rebuild r2/final -> rerun chain.sh + gates.sh. Results of the old build: r2/finalruns-a4214956a.
- 11:25 format_record + driver --lib 348 pass with the field in KeyScopes; new driver test a_signature_formed_inside_another_keeps_its_closures (12 tests). Running: lints, partial_args (r2/g2.log, g3.log). Then commit, release build -> r2/final, `bash r2/lead-attack.sh r2/final/kiln++` (must be differences=0; send line), chain.sh, gates.sh, cls.py for arms+places (each against main), cost median of 3.
- 11:45 HEAD 79583a38b (forming_signatures in KeyScopes, helper count_completed_poison, lints pass, test not yet rerun). r2/after.sh (after.pid, after.log): waits for the driver test, release build -> r2/final, attack script. Old build in r2/final-a4214956a. Then chain.sh + gates.sh.
- 11:58 r2/final = 79583a38b (sha dd74efe0..), attack 40/0, cost median in r2/cost.log (off +0.004%, keys +0.12%), sent to parent. chain.sh + gates.sh running on it. Left: units.sh + records-off comparison, PR marks, head time after first gates.
- 12:30 matrix 1512/12096 reported 0. NEW GATE cut_rows (kiln_driver --test front_end_cut_rows) running first (gates/cut_rows.log; common.md end has the bless rule); gates.sh stopped, restart after it. units: 12/12 identical to main. r2/off5.out = records-off with exit codes.
- 12:55 HEAD 8e0650401 (cut-rows digests +160 bytes; test only, build r2/final of 79583a38b still valid). gates.sh restarted on it (cut_rows added). Sets all clean, cmpn2.log = once/twice vs main. Running: ddFinal (chain), gates, off6. Then PR marks @@..@@ -> pr-body.md, REPORT.md.
- 13:00 PR marks left: @@CORPUS@@ @@SETS@@ @@DIGEST@@ @@GATES@@. ddFinal so far = same 16 tests/106 lines, no key change. Head message must name 79583a38b (compiler source, r2/final) and 8e0650401 (head) and which runs on which; send head time when the drv- group of gates has started.
- 12:42 r2/norm.py ddFinal: classifies DIFF (resource path only / spec-miss only / other). At 13000: 122 path, 72 spec-miss, 0 other.
- 13:15 coordinator: new PCH identity component 'written-reference misses' = 1 (pch_snapshot.rs, spec/pch.md, changelog, test old_written_reference_misses_replay), uncommitted. No image step needed (r2/old/img*.py). gates stopped; after commit: release build to r2/final3, rerun r2/old/old.py with bin/head=new, gates.sh on new head. PR body: replace 'No format step' text with PCH/module/image results.
- 13:35 HEAD 8253d7cdd (PCH identity component), sent to parent. after3.sh: release -> r2/final3, gates.sh, attack, old3.log. PR marks left: OLDPCH CORPUS SETS DIGEST GATES.
- 13:20 corpus DONE: 41956/224 diff/0 missing = 72 spec-miss (18 tests, 114 lines), 126 path (32 tests), 26 crash reports (7 files) same on main by rerun. Gates reduced (step 4 dropped, land run covers). No commit without telling parent.
- 13:25 parent has PR body path (pr-body.new.md, marks DIGEST, GATES open). final3 built from 8253d7cdd, attack 40/0, old PCH 56/56 replayed equal. gates.sh running on 8253d7cdd (driver-lib 348/0); sweepfull.log keys sweep on 79583a38b build running.
- 13:49 keys sweep rc=0 (sweepfull.log); wide cargo gate at 63 of ~220 binaries
- 14:27 LAND RUN RED + local: written_refs_carry keys_leave_the_corpus_dump_unchanged, partial-arg-reflect-name 51:29 M::in miss has no account with keys on. FIRST. Also later: IR comparison (off6, 1157) used C++20 fallback -> state or repeat at C++26.
- 14:40 cause: test rule compares owner M::in with key M<S>::in; account is there (unaccounted-misses=1); same shape on main (r2/carry/main_member.cpp). Fix in written_refs_carry.rs (member_partial_arguments shared by both rules) UNCOMMITTED, waits for parent's OK. gates.sh script stopped, its cargo call runs on (kiln_parse etc.).
- 14:55 SECOND failure in same carry test: r2/carry/f1..f7.cpp: failed deduction on ^^T::size has no spec-miss with keys OFF (f1,f3,f4) though keys on shows it. Investigating note_reflected_name_miss (written_specs.rs:1253). Not yet told parent.
- 15:10 cause of 2nd failure: miss_attempt_key (subst/mod.rs) only acts inside a key scope, so keys OFF a failed attempt on ^^T::x is silent. Trial edit (uncommitted): note_attempted_written_miss otherwise. Release trial build r2/rel4.sh -> r2/final4. Test programs r2/carry/f*.cpp g*.cpp
- 15:25 r2/carry/onoff.py (keys off vs on, all diffs): on final3 only the two known differences in 614 written_refs files. Parent: rule in test may accept only discarded-no-key line gone when FAILED key of same template counts it, numbers agree; show lines + spec sentence first; time list wanted.
