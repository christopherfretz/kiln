# WP-5560 step 2: PARKED by the coordinator 2026-12-23 14:18 local. Nothing of mine runs any more.

Head f45bfcbfd1a4fd98fb8215952de98604bf1b7557 (branch ext/wp-5560, worktree clean, pushed by the lead). NOT gated.
Lands after WP-5663 (merged in at 709aabbbf). Rules: $B/subagent-briefs/common.md, brief $B/subagent-briefs/wp-5560.md (its end binds).
Paths below are under $B/wp-5560-probes unless absolute. The target dir may be deleted; bin/final holds the debug kiln, kiln++, xtask
of c8b8cd81e (product code equal to the head's; f45bfcbfd changes one test line). bin/relfin does not exist: the release build was stopped.

## What passed, at which sha
- c8b8cd81e = the last product-code change (`probe_reflect_operand`, written_refs/reflect.rs). At its tree: `reflect_operand_refs` 9 passed
  (fin/s1-ops.log), with the 18 operands beside controls; the file meta.reflection.extract/pointer-variable-closure-pointer.cpp with keys in a debug build;
  `pch_snapshot snapshot_without` 1 passed (fin/s1-pch.log: refuses 353 and 358).
- `modules_bmi kind2_`: 47 passed, 1 FAILED (fin/s1-bmi.log): `kind2_image_without_reflection_operands_is_refused` expected column 41, the dump says 42.
  It stopped BEFORE the refusals of 225 and 228 were tried. Column fixed in f45bfcbfd. THE RERUN IS OPEN: this test has never passed.
- bdf7946f2 or a little before (product code WITHOUT the fix and without the clippy splits; all must run again at the head): dlib, inplace, carry, pch, bmi,
  reflected_entity, written_refs_outcome + written_ref_keys, ecost, ast, sema --lib, xtask rc=0 (g5-*-sum.log), ns_requal rc=0 (g3).
  cutrows failed there, digests re-taken in 844267f5a, NEVER rerun since.
- lints: FAILED at bdf7946f2 and ea30ded64 (clippy: long functions, single match). The causes seen are fixed; no lints run since. Clippy stops at the first failing
  crate, so kiln_driver, xtask and the tests may still show more.
- Stale files, before the fix (bin/fin, stale/out2.txt): PCH refused 353/359, replayed module no difference, image refused 225/229, 12 marked rows each.
- Mutants all killed, before the fix (list in pr-body.md). No mutant was built for the two calls of `probe_reflect_operand`. The release build
  before the fix is evidence for both together: 7 of the 18 operands certified wrongly (`^^lam ^^f ^^vt ^^ft ^^K ^^x ^^T::x`; the last is the per-specialization call).
- guard.txt: the 490 files with `^^` give the same dump before and after bdf7946f2.

## Certificates over the corpus
- Before the fix against main: whole corpus, 10,488 files, 779,653 key accounts, 0 cert changes (cert3.txt).
- The fix (keys pass over the files with `^^`, debug build): PARTIAL, 61 files done of the list (490 names in caret.txt plus every other file whose dump has a marked
  row), 48,569 key accounts: LOST 0, GAINED 0, against the build before the fix and against main (corpus/fix-1, certfix-partial.txt).
  The other files are open. A gain anywhere: stop and tell the lead. Losses: list per cause.
- Files outside that list cannot change by the fix: a reading (both calls are reached only from a `^^` operand).
- Tools: `caretsweep.py <kiln> <dir> 1` (starts from the beginning, writes index.tsv at the end), then `certfix.py <dir under corpus>`.
  The debug build did about 60 files in 35 minutes under load: use a release build.

## To run when it reopens, in this order
1. Build cache gone? `b.sh fin/s1-bins.log build --bins -p kiln_driver -p xtask`, copy kiln, kiln++, xtask to bin/final.
2. `b.sh fin/s1-bmi.log test -p kiln_driver --no-fail-fast --test modules_bmi image_`  (the open refusal test)
3. `b.sh fin/rel.log build --release -p kiln_driver --bins`, copy kiln++ and kiln to bin/relfin; `mkdir -p corpus/fixr-1`;
   `nice -n 15 python3 caretsweep.py $PWD/bin/relfin/kiln++ corpus/fixr-1 1`; `python3 certfix.py fixr-1`
   (`relq.sh <pid of the release build>` does the copy, the sweep and then 5; it expects the build's log in fin/rel.log)
4. `fin.sh`: lints, kiln_driver --lib (format_record), modules_bmi image_, front_end_cut_rows, all of kiln_driver, all of kiln_parse, xtask, kiln_entry_cost,
   the other workspace packages. Summary fin-sum.log, ends ALL. Its `failed=` also counts the "test result: FAILED" line, so 2 means 1.
   Start it with `nohup setsid ./fin.sh >/dev/null 2>&1 & echo $! > fin.pid`.
5. `conf-fin.sh` (release kiln++, xtask from bin/final): `KILN_ORACLE=19 xtask test --compiler <kiln++> tests/conformance` (no --oracle), the same at level 22,
   written_refs with --bmi-kind 1 and 2, `xtask written-refs census --check --verify --suite conformance`. Summary conf-fin-sum.log, ends ALL.
   No full level 19 or level 22 run has finished yet.
6. Keys sweep of the new tests (k19.sh sets the libc++ 19 tree; point it to bin/final first):
   `bin/final/xtask test --compiler $PWD/k19.sh --written-ref-keys-sweep tests/conformance/written_refs/reflect-operand*.cpp tests/conformance/expr.reflect/operand-refs*.cpp`
   (from the worktree, `ulimit -v 16777216`, KILN_GCC=<g++ 16.1> KILN_REQUIRE_GCC=1). Before the fix: 10 passed, no ceiling lines needed.
7. Extents check: not rerun since the fix and the splits (ext.sh, extents.log).
8. Stale files on the final commit, in stale/: `$B/subagent-briefs/stale-files.sh $B/bin/main-301d44dbb/kiln++ <head kiln++> m2.cppm use2.cpp
   -std=c++26 -freflection -fclang-compat=22 -fkiln-written-refs -- -fkiln-dump-written-refs -fsyntax-only`
At a merge of main: PCH 359 / IMAGE 229 must be strictly above main's, else the lead gives a number.

## What pr-body.md still needs
- `@@CERTFIX@@`: count and list of keys that lose the certificate through `^^d`, gains (must be 0), total; what it costs reflection-heavy code. A line in the
  changed-answers table: "certificate -> refusal for a key that names `^^d` of an unaccounted declaration".
- `@@KEYEQ@@`: equal dumps of the keys pass (before the fix 10,040, cmpall1.txt; take it again after the fix).
- The debug-build stop: pointer-variable-closure-pointer.cpp, "named entity with extent bit reached row funnel without probe: 'lam'", cause: `^^d` did not read the declaration.
- `@@GATES@@`, with the command of the level 19 run, and that the arm lanes are not covered (x86_64 host).
- The new test in "Tests"; the cost table was measured before the fix. The corpus table's rows were taken before the fix too (its counts: pass without keys, cmpall0.txt).
- Grep for host paths before use.

## To delete at the end, by explicit path
$B/wp-5560-mut, $B/target-wp-5560-mut, $B/wp-5560-probes/cmain, $B/wp-5560-probes/corpus, $T/stale.s6BrF6, $T/stale.Thr2HP, $T/stale.MakIKb, $T/x5560a
