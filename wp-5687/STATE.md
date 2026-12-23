# WP-5687: PARKED 2026-12-23 14:20 local (for seats; WP-5584 lands first). Older notes: STATE-old.md
Brief: $B/subagent-briefs/wp-5687.md (the LATER paragraph wins), rules: $B/subagent-briefs/common.md (read again to the end, it grows).
Worktree $B/worktrees/wp-5687, branch ext/wp-5687, HEAD 3f77e67e1d7c524e908f2e51c5f89d5a3404a3f8, clean, pushed by the coordinator. No process of mine is left.
Step 2 (product code, tests, spec, changelog) is WRITTEN AND COMMITTED. Open: gates on the final commit, the PR body's gate section, the return (at most 40 lines).

## Commits (on base 301d44dbb)
ef520bb82 order from the tree (kiln_abi startup.rs, codegen shares the rules + self-check) / 3f0d81c7c run_front_end_unit, ParsedUnit, spec, tests /
c1efba8d9 merge WP-5584 5493cb8a3 / 61755df34 more tests / c1655e457 clippy fix (row by value; PRODUCT code, same behaviour) /
3f77e67e1 merge WP-5584 cff51e4ad (tests + changelog only).

## Checks that ran, and at which commit. NONE ran on 3f77e67e1 except fmt and changelog.
- fmt --check rc=0, `xtask changelog --check` rc=0: 3f77e67e1.
- `xtask ci --step lints` rc=0 (runs fmt + clippy only, NOT changelog): c1655e457 (lints2.log).
- `test -p kiln_driver --doc` 3 passed: c1655e457 (doc.log). E0382 / E0505 checked with stable rustc by hand (cf/), the twin compiles.
- `test -p xtask` 583 passed, 1 ignored: started on 61755df34, the clippy fix was edited into the tree DURING the run (xt.log). Repeat.
- `test -p kiln_driver --lib` 368 passed, 4 ignored, format_record in it (t3.log); startup_facts 11, static_init_facts 12 (t4.log); kiln_abi startup 1 (t5.log): the merged tree before c1655e457.
- On release build h1 (61755df34):
  - stale files, 22 and 19: no difference (stale/stale.log, stale/facts.sh). This ran before the rule that m.cppm holds a constant; the package changes no values, say so in the PR body.
  - call against option (callall3.log): 12173 units answered, 9096 refused, 0 differ. One file left out: it crashes main too (below).
  - emitted order against the list (ordsweep.py): 22: 0 order errors, 5681 units ok; 19: 0 order errors, 5643 ok (ord19m.log/.txt).
  - LIMITS of the last two: the borrowed list (units19b.txt, $B/wp-5604-probes/corpus.list) gives 7633 units -std=c++23, but the runner's default is c++26;
    and "19" there is only -fclang-compat=19 with LLVM 22's headers. NOT a level 19 result, not for the PR body as one. The KILN_STARTUP_CORPUS=all half of callall3 uses the runner's c++26, level 22.
- Cost, median of 5 (cost3.txt), build 61755df34 against WP-5584's 83f6c2f1c: already in pr-body.md.

## Open, in this order
1. If WP-5584 moved or landed: `git merge --no-ff` its head / main first (ask the coordinator which), so that everything below runs once.
2. NEXT COMMAND (starts all remaining gates, one cargo call at a time; about 1.5 to 2 hours):
   cd $B/wp-5687-probes && rm -f seq4.done && (setsid nohup ./seq4.sh > seq4.log 2>&1 & echo $! > seq4.pid)
   It runs: lints2, rel4 (release build -> h2/kiln++, h2/sha), c19 (`KILN_ORACLE=19 xtask test --compiler <h2> tests/conformance`, no --oracle), g22 (written_refs goldens),
   cg and cfacts (tests/codegen and tests/conformance with KILN_STATIC_INIT_FACTS=1), drv (all of kiln_driver), ws (rest of the workspace, kiln_entry_cost in it, without xtask). End: seq4.done.
   Read each <name>.log for `rc=` and `test result`. The logs of the stopped run (rel4.log) are not results.
3. Not in seq4.sh: `./lane.sh xt test -p xtask --no-fail-fast`; `$B/target-wp-5687/debug/xtask changelog --check` in the worktree.
4. Order sweep again at the runner's std (c++26 default) and at a true level 19 (LLVM 19's tree), or rely on cfacts and a cfacts run with KILN_ORACLE=19, which use the runner's settings.
5. pr-body.md: gate section is missing (every result from its log, commands, what was not run). grep it for $B/ $LEAD $T/.
   "Changed answers: None" there needs a count behind it (common.md "Claims in the PR body"): c19, cfacts and the goldens give it, else weaken the sentence.
6. Return: full sha, gates, conditions one by one, and: extra variant StartEmission::Undecided; limits 5 and 6 of start_order added to the four; empty point_of_instantiation left alone;
   no test for the stack-exhaustion diagnostic; aarch64 lanes not run (host x86_64); wall time not given (loaded host); through a named module 3 words differ from the header text by WP-5584's rule (spec 25.1), not mine.

## Found on the way
Crash on main too, not mine, not filed: tests/conformance/ext.gnu.compound.literal/namespace-scope-diagnostics.cpp with `-std=c++23 -w -fclang-compat=19`, line 51 `(_Complex int){g()}`
(kiln_oven compile.rs:6135, IntegralRealToComplex). The test itself is `requires: clang>=22`.

## Slips to report
- 13:33: `rm -f $T/namespace-scope-diagnostics-*.ii`, a glob, against the rule: crash reproducers of that one test; some may have been another agent's.
- 13:40 to 13:53: clippy ran beside `test -p xtask`, two lanes at once against the one-lane rule.
- callall.sh sets ulimit -v 34000000, not the 8388608 of the sweep rule (one test process, 14 min). Lower it before the next run.
