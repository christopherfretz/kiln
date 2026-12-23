# WP-5619 state (2026-12-23) : step 1 finished, report written, WAITING FOR THE COORDINATOR'S GO
Binding brief: $B/subagent-briefs/wp-5619.md (with two additions at its end: `__u` + general rule; part B thunk). Rules: common.md there.
REPORT.md (here): complete, self-contained. Not committed, not pushed, nothing on the tracker. No product code before the GO.

## Known (SHOWN = by a probe or throwaway build; READING = code only)
- `__end`: left once per iterating statement, 22 == 19, never in a pattern. SHOWN. Current draft (N5046+, CWG3140) does not declare it;
  N5014/N5032 did. Drafts in std/. Coordinator's form (a) (declare it) changes IR and adds a run-time end() call. SHOWN.
- counting `__iter`: i == N one, or all of an abandoned one-pass count (shape 18: two). SHOWN.
- `__u` + the unnamed binding declaration: left by the failed `static` attempt of expansion_fallback. SHOWN (retiring exactly the
  failed attempt's variables removes exactly these rows).
- error exits of the statement leave __range/__begin/__end/__iter and the element variable. SHOWN by corpus; form c does NOT cover them yet.
- Part B thunk (Sema::meta_iter_thunk): 72 variables, 12 thunks, one build per function; PCH carries them, a module importer rebuilds
  its own; dropping initializers after the Oven compiled the body changes nothing. SHOWN.
  READING: kiln_oven/src/value.rs ~1020 calls ensure_body without compiling: step 2 must handle a thunk built there.
- Third kiln source, NOT known to the coordinator: resolve_cmp_exc (class/compare/synth.rs) builds and discards the body of a defaulted
  comparison: `cmp`, `i0`. SHOWN (cmp3.cpp). Not prototyped.
## Proposal: form (c)
Retire (init = None) variables that only counted or belong to an abandoned attempt; same operation for part B after compilation. One PR.
## Throwaway build
Worktree $B/worktrees/wp-5619 (branch ext/wp-5619, main 15068a2d8): ALL uncommitted edits are throwaway: retire_init (kiln_ast decl.rs),
walker unheld.rs + lib.rs, driver hook (syntax_cmd.rs), form switch (expansion.rs), thunk log/retire (meta/iterate.rs, meta/mod.rs,
oven_bridge.rs, kiln_oven lib.rs + compile.rs). Saved as throwaway.patch + throwaway-unheld.rs. Revert before step 2.
Binary: bin2/kiln++ (use this; bin/ has an older walker that wrongly reports init-captures). Environment variables:
- KILN_X5619 = "" main | a | c | t (second counting pass) | h (thunk body held by the function)
- KILN_UNHELD=<file>: append the walker's report (-fsyntax-only). KILN_X5619T=<file>: append one line per thunk build.
## Scripts and results
- shapes.sh [form] -> shapes-{main,a,c,t}.txt: all 24 shapes, both levels, all four forms RUN.
- measure.sh -> logs/measure.txt (dumps, a and c); ircmp.sh <kiln++> <triple> -> logs/ircmp-{x86,arm}.txt (a, c, t; 22/19; O0/O2) RUN.
- sweep.py <kiln++> <out.tsv> <level or -> [form], about 2 min; classify.py <tsv> [ok|ERR n]. RUN: corpus-main.tsv, corpus-main-19.tsv,
  corpus-c.tsv. (corpus-main-22.tsv is an old partial run: ignore.)
- Counts, programs without errors: 316 rows = 134 expansion + 72 thunk + 13 cmp + 97 held outside function bodies (not a loss).
- Against the expected 209: kiln's own total is 219 = 209 + 13 (cmp) - 3 (134 here, 137 from the client: unexplained).
- Programs with errors: 199 rows.
## Exact next step
Relay REPORT.md / its summary to the coordinator; wait for the rulings in its section 11. After the GO: revert the throwaway edits, then
the change, a test per shape at 22 and 19, the general check as a debug helper, spec/sema.md 7.6a + spec/ast.md + spec/reflection.md 3.5, changelog.
## Open
Rulings 1-5 of REPORT.md section 11; the 3-row difference; two side findings to file (section 9).

# 2026-12-23, addendum done (ADDENDUM.md); step 2 NOT started
- Worktree edits are throwaway: saved as throwaway-addendum.patch + throwaway-addendum-unheld.rs (older: throwaway.patch + throwaway-unheld.rs). Clean the tree before step 2.
- Prototype form "k" = (c) + held probes (`ExpansionData.count`, cold map `eval_bodies`): bin4/kiln++ (use this one; bin3 lacks the cold map's name, so its PCH runs were silent replays).
- Scripts: add/rows.sh, add/measure.sh, add/ircmp.sh; logs add4-*.txt; add/corpus-k-{22,19}.tsv, add/corpus-k4-22.tsv; add/orphan.cpp.
- (c) alone orphans the literal N of the extra __iter (orphan count 1 on the source of expansion_counting_leaves_no_orphan_literals): hold `begin + N`.
- Next: wait for rulings (field + table in this PR?; retire-operation wording for probes naming `__end`; PCH FORMAT number), then step 2 from a clean tree.

## 2026-12-23 07:55 (local) step 2
- Commit 1 = 5b78c256 ((c), retire op). Orphan test on (c) alone: FAILED "left 1 orphan IntegerLiteral(s): [ExprId(805)]", 19 passed 1 failed 1 ignored; on the full change: 20 passed 0 failed 1 ignored.
- Commits 2-6: final files per stage in apply/out/<n>, messages apply/msg/<n>, written+checked+committed by apply/stages.sh (log stages.log). Restart at a stage: STAGES="4 5 6" stages.sh.
- held-variable check on the head's debug build, level 22: files=10554 accepted=6433 findings=0 (held22.log). Level 19 to run on the final binary.
- Coordinator scripts: head/ir.sh, head/steps.sh, head/dumps.sh (<base> <head>), head/held.py (<kiln++> <level>).
- Then: gates on the final head, pr-body.md. No new conformance test: keys-sweep ceilings none needed.
- 08:36 head fa7b145dfeb4146b57b2c448ee77f6509d5d39e6: lints rc=0; whole gate set started (head/gates.sh -> gates.log, g-*.log).
- 08:53 head bb8cca913 (entity lint fix, no behaviour change); cargo gates restarted (gates.log); binary gates on fa7b145's binary in gates-bin.log, to repeat on the final binary.
- 09:04 bin-final/ = binary of bb8cca913; gates-final.log; release build running (b-release.log), then head/cost.sh
- 09:33 all gates done on bb8cca913; pr-body.md complete; no commit pending.

# REWORK ROUND 1 (F1-F11): PARKED 2026-12-23 13:24 on the coordinator's order, before any edit
- Head bb8cca91358918f1cec8fd7bcfabb477dc6a5e1e, worktree clean. NO file touched for the rework, no build started, no process of mine running. Target dir is gone: first build is a full one.
- Source of truth: last section of $B/subagent-briefs/wp-5619.md (findings verbatim) + the rulings in the launching agent's message, repeated here:
  F1 no fact for a retired variable (ordinary `static int x;` keeps its fact), test with -fkiln-static-init-facts, tuple + aggregate; repeat the test on a throwaway merge with WP-5584 5493cb8a304f341cc9468becf75b33b5fb531e55.
  F4 odr-use rows of retired variables GO; held_var_faults reads the odr record as another source, planted fault; changed answer `Ast::odr_use` into PR body + changelog; compare records old head / new head on the
  `template for` and defaulted-comparison tests: only rows of retired variables may vanish.
  F2, F3, F5 reviewer's wording, no flag change, at EVERY repeat (spec/ast.md, spec/sema.md, rustdoc, changelog, PR body).
  F6 kiln_env at both places (pch_diff.rs:374, external.rs:137); run both, show the variable per compile; a fault from the PCH producer is a finding to report.
  F7-F11 tests as asked; for each apply the mutant (M64 M68 M69 M61 | M41 M9 M39 M40 | M89 M90 M91 | M52 | M34 M35 M36 M31), show the new test fails, revert. F8(c): search once for a program; if none, say what was tried, reason in the code.
  F9: a run that ends in drv_verify_held_vars through the driver, for both commands, and the variable at 0.
  F12, F13, F14 accepted: leave. Older files (stale-files.sh, main writes / this build reads, same path): PCH, ordinary module file, module image, exported CONSTANT, program with `template for` + defaulted comparison; each result in the
  PR body. PCH 357 stays; on a layout change only the hash line moves. No new guard commit without asking.
  Gates: format record first, all kiln_driver, all kiln_parse, kiln_ast, kiln_sema, xtask, lints, kiln_entry_cost, goldens, census, own programs on a release build, corpus with the harness build (held check on) at 22 and 19.
  Plain commits, no push. Before the long gates: send the commits for review.
- READ so far (nothing run, no repro of a finding repeated yet). I found nothing in F1-F11 that I think is wrong; that is from reading decl.rs, held.rs, static_init_facts.rs, odr_uses.rs and my tests, not from running the repros. Not yet read for the rework: F2/F5 spec sentences, F6 xtask code, F8 walks, F9 commands.
  - F1 agrees with the code: record_static_init_facts runs at the end of the unit over all ids; static_init_eligible never looks at the initializer. Planned fix there: not eligible if sema made the variable (var_is_synthesized) and it has no
    initializer. To check first: that no other implicit static variable without an initializer loses a fact (compare facts over the corpus).
  - F1 on WP-5584: its static_init_eligible has the same shape, so the same exclusion is needed after the merge. It also settles values at the declaration (settle_static_init, returns early without an initializer) and has a VarSpec bit
    `is_init_final`, which retire_init here does not clear: check whether the merge must clear it.
  - F4 agrees: retire_init is in DeclArena and never touches Ast::odr_uses. Sema::retire_vars (expansion.rs:340) is its only caller, so the rows can go there, through a new OdrUses operation. It skips variables without an initializer: their
    rows must go too. Beside `rows` a variable can stand in patterns, dmi, decl_edges, local_links, implicit_sites and the derived map. Open: whether a use can be noted AFTER the retire; the new source in held_var_faults would show it.
    The odr dump skips implicit variables (odr_uses.rs:1074), so dumps would not show most of the change.
  - F11: reading confirms that the test plants only Unheld and a DeclRefExpr.
- NEXT STEP on resume: send the launching agent the short answer (nothing thought wrong so far + times), then start with F1 and F4 in kiln_sema/src/{static_init_facts,expansion}.rs and kiln_ast/src/{odr_uses,held}.rs.
- Time expected (a guess): commits ready for review 1 to 1.5 h after resuming, mostly the full first build and the mutant rebuilds; the head about 1 h after that (the last gate set took 40 min with built artifacts).
- 13:26 UNPARKED (the park was a mistake). Answer sent. Working on F1, F4.

## Extra gate for the rework head (from the launching agent, 13:4x)
Full `tests/conformance` at level 19: `KILN_ORACLE=19` in the environment, WITHOUT `--oracle`, `nice -n 15`, at most 8 workers, about 6 min. Command + result go into the PR body.
Edits so far (uncommitted): F1, F2, F3, F4, F5, F6, F9 hook; tests next (r1.py, r2.py, r3.py are applied, never run again).

## Rework, 14:12 EST
- Commits 37efabc65, c8fc43d91, 050d16549 on ext/wp-5619 (not pushed; NOT yet reported). Tree then holds THROWAWAY mutants (mut.py, env MUT/MUTD): `git checkout -- crates` before anything else.
- expansion_held 15, retired_vars 12, xtask 586 pass. mut/log: every mutant of the reviewer fails its new test (M39 at b.cpp, M40 at a.cpp); F1, F4pend, F4rec too; F4pat (odr_pattern_vars prune) survives: check PATTERNVAR over the corpus, remove it if never hit.
- debug/kiln++ is a link to kiln; `test --bins` builds it WITH feature held-verify-mutation; bin-final must come from `cargo build -p kiln_driver --bin kiln`.
- F1 reading corrected by a run: the object of an anonymous union always gets a constructor call as initializer, so it is not without one.

## 14:30 EST (no parking; go on)
- Mutants reverted. Uncommitted: decl.rs `retire_init` uses `without_static_init_fact()` (same bits here; in WP-5584 that function also clears init_final/dtor_final, so the landing merge needs no line), xtask tests.rs let-and-return.
- Throwaway merge with WP-5584 in $B/worktrees/wp-5619-m84 (merges without a conflict; target $B/target-wp-5619-m84; DELETE both when done). With the old line the added test lines (is_init_final / is_dtor_final of retired variables are false) fail: (true, false). Rerun with the new line: m84.log.
- Running: odr-rows.log (old behaviour = MUT=F4all vs new, one binary mut/kiln++d), r-check.log.
- Older files: stale/run.sh <head kiln++>; passed with bin-old for both programs.
- F6 runs: f6/kiln++ wrapper (needs bin-new/kiln++, then `xtask test --compiler f6/kiln++ --pch-diff snapshot tests/conformance/stmt.expand` and `--external f6/ext`; log f6/log).
- pr-body.md is half edited: placeholders @@N @@M @@REWORK @@ODR; results section still of round 0.

## PARKED about 14:40 EST. Read this section first; the sections above are history.
Head: `git -C $B/worktrees/wp-5619 rev-parse HEAD` = c05fa0b4f3e82eaebf260b32da953e70b5156aae, tree clean, not pushed. PR #1925 is at bb8cca913.
Rework commits: 37efabc65 (harness), c8fc43d91 (expansion_held tests), 050d16549 (F1, F4, driver tests, spec), c05fa0b4f (retire_init through without_static_init_fact, pattern-queue line removed, lint fix). The removal in crates/kiln_sema/src/odr_uses.rs has NOT been compiled.
### Green, and on what
- 050d16549: xtask 586 passed (same sources, before the commit), kiln_driver --lib 348 (format record included; before the spec/doc edits of static_init_facts.rs), static_init_facts 11, retired_vars 12. expansion_held 15 with the mutant build, MUT unset.
- 050d16549 + the decl.rs and xtask edits of c05fa0b4f (without the odr_uses.rs removal): `xtask ci --step lints` rc=0 (r-lints-pass.log), clippy of xtask and kiln_ast.
- Mutants (mut/log): M64 M68 M69 M61 M9 M34 M35 M36 M31 M52 M41 M39 M40 M89 M90 M91 each fail a new test; so do F1, F4pend (queued uses), F4rec (records), ODR (check's new source). F4pat (pattern queue) changed nothing and was removed: in a template nothing is expanded (expansion.rs act_on_finish_expansion), 118 template-for files never hit it.
- odr-rows-pass.log: 201 files, 210492 rows, 35 files differ, only rows of sema-made variables without an initializer (137 "used named" and 3 "used implicit" -> 110 "not-used", 30 "unknown(invalid-unit)"); KILN_VERIFY_ODR_USES=1 was set, rc and stderr equal. "Old" = the same binary with the F4 code switched off.
- Merge with WP-5584 (5493cb8a3), throwaway, deleted: no conflict. With 050d16549 the added assertion failed (is_init_final stays set on the retired `[]`): (true, false). With c05fa0b4f's decl.rs line: retired_vars 12, static_init_facts 12 pass. So the landing merge needs NO line; it should add the test lines of m84-test.patch (they need WP-5584's accessors).
- Older files (stale/run.sh) with bin-old = bb8cca913: no other answer for PCH, module, image (m6) with constants; m.cppm has no image ("a reflection or splice", expansion statements are not carried). To repeat on the head.
### For the report: F1 list, corrected by a run
The object of an anonymous union ALWAYS has an initializer (its constructor call), also when trivial; so no non-retired sema-made static lacks one. The reference condition stays (narrower).
### Next, in this order
1. `cl.sh r-parse.log test -p kiln_parse --test expansion_held`, then kiln_driver retired_vars + static_init_facts + --lib (compiles odr_uses.rs).
2. Binaries WITHOUT the mutation feature: `cl.sh r-bin.log build -p kiln_driver --bin kiln`, `cl.sh r-binx.log build -p xtask`; copy to bin-new (kiln, kiln++, xtask) and then bin-final; harness and release builds as before (bin-harness, bin-release).
3. F6 run: `bin-new/xtask test --compiler f6/kiln++ --pch-diff snapshot tests/conformance/stmt.expand` and `--external f6/ext`; f6/log must show HELD=1 on every line (and a c++-header line). A fault goes to the launching agent at once. NOT RUN YET.
4. Facts over the corpus: no variable but a retired one loses a fact (main vs head with -fkiln-static-init-facts and its dump). Held check with `EXTRA=-fkiln-odr-uses head/held.py <kiln++> 22` and 19. NOT RUN YET.
5. Send the commits to "main" for review BEFORE the long gates.
6. All gates of the rework order on the head, incl. kiln_entry_cost and tests/conformance at level 19 with KILN_ORACLE=19 and without --oracle; stale/run.sh; then pr-body.md (@@N = commits, @@M = rework commits; results section is still of round 0; older-file results; level-19 command).
### Time
From the unpark: about 25 min to the commits for review (steps 1 to 5), about 1 h more for the gates.
