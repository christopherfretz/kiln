# PARKED 2026-12-23 10:33Z by the coordinator. Do NOT work on this until the tracker says ready again.
The subagent was stopped mid-work. The worktree is left as it was (uncommitted; backup: parked.patch + parked-untracked.tar here, base 15068a2d8).
ss_new.rs (05:33 local) is the agent's last draft of crates/kiln_sema/src/startup_summary.rs, a cheaper walk; whether the worktree's copy already has it: diff the two.
cg.* are its callgrind profiles of the inst_int / inst_arr shapes. Nothing from after the restart is tested. The text below is older than that.

# WP-5604 STATE (2026-12-23 10:13Z), written for someone with no memory of this package

## Read first
- $B/subagent-briefs/common.md (rules) and $B/subagent-briefs/wp-5604.md (brief; the last two sections are the binding rulings).
- REPORT.md here = step-1 report (accepted). All 4 rulings are final: caps incl. a total-work cap per unit (over a cap = UNDECIDED); the 4096-element
  list cap stays; a class-scope explicit specialization re-made by instantiation counts as instantiated; importing units read true on both bits, NO image storage.
- Order of step 2: (1) wp5622.md; (2) caps with 10x spare, 0 units lost on the 220+34 real units and both all-headers units, each of the six synthetic shapes
  at most +3 % instructions and +3 % peak or undecided; (3) product code on ext/wp-5604, merging ext/wp-5584 with `git merge --no-ff` (never touch its worktree; the
  coordinator gives its final head); (4) tests; (5) no image storage; (6) pr-body.md (option, environment switches and which are product/test-only, caps, pub API, "no format change").
- THREE CONDITIONS on the dump line and the API: count of variables undecided BY A CAP separate (all caps, list cap included); the line names an import as
  the cause when it forces the bits; the spec lists the 9 over-reporting forms as stated limits.
- Return to the launcher: head sha + base, each condition with results copied from output, what was not run, pr-body.md. Say when the final binary for wall time is ready (wall.sh must then use it).

## Done
- Step 1. Branch proto/wp-5604 = 72f5ce3bc95e1adfee49605ab8591068ada28b9f, pushed, used by the client: LEAVE UNCHANGED.
- wp5622.md is READY (generators, flags, 140.5 G against 6.17 G instructions on main 15068a2d8). Its .cpp files are in wp5622/.
- Worktree $B/worktrees/wp-5604 now sits on branch ext/wp-5604, created at main 15068a2d8. NOTHING COMMITTED on it yet.

## Uncommitted work in the worktree: NOT KNOWN TO COMPILE (the first build was stopped while it compiled kiln_ast; kiln_oven, kiln_sema, kiln_parse and kiln_driver were not reached). Expect small compile errors.
Backup: s2-uncommitted.patch (tracked files) + s2-startup.rs + s2-startup_summary.rs (the two untracked files).
It starts from the prototype's files (`git restore --source=proto/wp-5604`) and changes them to product form:
- kiln_oven/src/stats.rs: new pub `Work {steps, bytes, made, limited}`. lib.rs: `Oven::set_caps(steps, bytes)`, `Oven::take_work()`, fields `capped`, `work`, `made_mark`;
  end_outermost adds steps and bytes. value.rs `eval_var_init`: with `capped`, the initializer of a variable that is read is charged to the reading evaluation (steps
  and bytes). vm.rs: `exec` sets `work.limited` on a step or memory limit; `new_bound` is now `&mut self` and sets it too. snap.rs: the 3 fields are `_`
  in put_state (still to do: the reader side if it does not compile, and a row in the table at the top of the file).
- kiln_ast/src/static_init.rs: `StartupSummary {instantiated_startup, two_startup_actions, forced_by_import, counts}`, `StartupCounts` (renamed fields:
  variables, instantiated, actions, actions_instantiated, undecided, undecided_instantiated, caps, unevaluated, evaluated), `StartupCaps {steps, memory, list, work}` + `total()`.
- kiln_ast/src/consts/mod.rs: `ConstMark.upaths` (truncate must remove union paths; also a real fix). decl.rs: `clear_lifetime_extended_value`.
- kiln_sema/src/startup_summary.rs (new): rewritten around `struct Evaluator`; trace, fingerprint check and all prototype environment switches removed; the caps are the
  constants at the top. A TEMPORARY block marked TEMP5604 prints steps/bytes/made/size/work per evaluation when the variable TEMP5604 is set: REMOVE it before committing.
- kiln_sema: lib.rs, class/mod.rs, class/virtual/mod.rs, static_init_facts.rs: as in the prototype (module, `compute_virtuals` export, helpers pub(crate)).
- kiln_parse: `ParseOptions::startup_summary` (default true), `ParsedTu::startup_summary`; designator.rs turns it off for its sub-parse.
- kiln_driver: startup.rs (new, the dump line: `forced_by=import|none undecided_by_cap=N cap_steps= cap_memory= cap_list= cap_work=`), env.rs `startup_summary`
  (KILN_STARTUP_SUMMARY=0, tests and measurements only), front_end.rs `FrontEnd::startup_summary` (the library accessor), args.rs flag, pch_snapshot.rs (identity exclusion +
  `single_pass_blocker` row), syntax_cmd.rs / codegen_cmd.rs. Not done: help.rs, spec, changelog, `cargo fmt` (module and `use` order).

## Caps: values are PLACEHOLDERS, not yet calibrated
VAR_STEPS 100000, VAR_BYTES 256 KiB (object size and abstract memory), LIST_ELEMENTS 4096 (ruled), UNIT_WORK 1000000, EVALUATION_WORK 64, RESET_AFTER 512, RESET_BYTES 256 KiB.
work = sum over evaluations of 64 + steps + (bytes + made + object size)/8. Work done once UNIT_WORK is passed: that variable and later ones that need an evaluation are undecided (cap_work).
Measured so far (step-1 data, out3/): the summary evaluates at most 20 variables in one real unit (FileCheck; then 16, 15, 10), 1 in the all-headers units. Steps and bytes per real unit: NOT measured.
Known from step 1: 400000 loop steps = +22 % instructions on a 2.5 G-instruction-class small unit, 20000 constexpr-constructor evaluations = +11.2 %, 50 tables of 256 = +11.9 %. 100000 steps is therefore probably near the +3 % line or over it: calibrate.
inst_int (+3.2 %) and inst_arr (+3.1 %) evaluate nothing (check by form): a cap does not help them; the walk itself must get cheaper, or say so and ask.

## Design facts found
- A lowered limit hit ANYWHERE in an evaluation (nested, or absorbed by `__builtin_constant_p`) must make the variable undecided AND drop the Oven: the Oven remembers
  "not constant" for the global that hit it, and the next variable could read a wrong Empty. That is `Work::limited` + `Evaluator::reset`. shapes2/bcp.cpp tests it (both `v` and `w` must not be empty).
- `alloc_static` ignores the memory limit: the 4 MB object of tab_bytes still cost +9 % peak with a 256 KiB (or 1 KiB) byte cap, so the size of the variable is checked first.
- WP-5584 has uncommitted edits in kiln_oven/src/value.rs and kiln_codegen: expect a small conflict in value.rs.

## Waits for WP-5584 (branch ext/wp-5584 was still at main 15068a2d8, uncommitted edits only)
The verdict at the declaration. Until then the 7 under-reports, program 2 and the 4 instantiated forms of program 1 (t02, t04, t06, t07) cannot pass. How the summary
takes that verdict is open: read their design first. Programs: $B/wp-5584-probes/b/ (n01, n02, t01..t09; read-only).
Planned, not written: `KILN_VERIFY_STARTUP_SUMMARY=1` (test-only, pattern of KILN_VERIFY_ODR_USES): summary first, then the full facts, an error where they differ or where the AST changed. Decide after WP-5584.

## Scripts (run in this folder)
- shapes.sh: one run each, summary off / on / full option, over shapes/*.cpp; uses bin3/kiln++, change the binary. shapes2/*.cpp are new adversarial shapes (never run).
- cost.py KILN insn|wall OUT RUNS list: interleaved on/off. wall.sh: the wall runs (34 units, about 98 s a round on a busy host; hold all three cargo locks); uses bin3, must use the final binary.
- facts.sh + cmp.py: per-variable agreement; they need the prototype's trace, so only bin3/bin4 can run them. Bits only: compare the dump line with and without -fkiln-static-init-facts.
- ident.py MAIN PROTO OUT [list], ident_norm.py: byte identity over 14 kinds of output. irlist2.sh / ir2.py / irbits2.py: against clang. NOT ir.py (it misnames start-up functions).
- Lists: allstd.list (6), support142.list + more.list + allstd.list = the 220, unitsall.list / wall.list (34), probes.list (537), corpus.list (10554), only26.list, def26.list.
- Binaries: bin3/kiln++ (measured in step 1), bin4/kiln++ (prototype head). The dump line's field names differ in the new code.

## Tried, did not work
A `pgrep -f` wait loop (matches itself). ir.py. Byte cap alone against tab_bytes. A step cap alone against inst_ctor and tab_crc50 (many small evaluations: hence the unit cap).

## Exact next step
In $B/worktrees/wp-5604 (branch ext/wp-5604): `cargo-lane.sh build --release -p kiln_driver --bin kiln` in the background (log build-s2.log), fix the compile errors, copy the binary
here with a `kiln++` name, run TEMP5604=1 over support142/more/allstd/unitsall to get the largest steps, bytes and work of a real variable and unit, set VAR_STEPS, VAR_BYTES, UNIT_WORK to at least 10 times
those (crates/kiln_sema/src/startup_summary.rs, top), then shapes.sh over shapes/ and shapes2/, then remove TEMP5604, fmt and commit.

## Open questions
- inst_int and inst_arr at +3.2 / +3.1 % with no evaluation: make the walk cheaper, or ask if that is acceptable.
- If a real unit needs more work than 1/10 of what +3 % on a small unit allows, the two conditions on the caps conflict: report it.
