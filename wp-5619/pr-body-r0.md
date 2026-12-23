WP-5619: retire the variables no statement declares, and keep what they selected

## Problem

`template for` ([stmt.expand], CWG3140) over a range counts its elements with variables of sema's own. `__end`, and the `__iter` at i == N, are in no statement, yet each kept its initializer; so did an abandoned structured binding declaration with its `__u`, the body that is made for the evaluator when a metafunction iterates a range argument, and a defaulted comparison's body built only for its exception specification. A tooling client that walks a function's statements therefore missed initialized variables of the function.

## Change (eight commits: six of code, then two that are lint fixes)

1. **One retire operation.** `DeclArena::retire_init` is the only way an initializer is ever cleared. It accepts a variable that sema made and that no statement, binding, capture or record names, except from the statement's `count` list or the thunk's table. A debug check refuses a variable that is written in the source; the check of commit 4 finds one that something else names. It retires `__end`, each `__iter` that is no element's, an abandoned binding declaration with its `__u`, and everything built for an expansion statement that failed. There is no mark: a retired variable has no initializer through any accessor.
2. **The thunk of an iterated range argument.** `__range1`, `__begin1`, `__end1`, `__kiln_elems0`, `__kiln_elem0_0`, `__kiln_elem0_1` and `__kiln_elem0_2` are retired when the evaluator is done with the body (`SemaBridge::body_done`), also where it only asked for the definition and compiled nothing, and where the body could not be built.
3. **Defaulted `<=>` / `==`.** The body built only to compute the exception specification loses the initializers of `cmp` and of its loop indices.
4. **A check.** `KILN_VERIFY_HELD_VARS=1`: in a unit without errors, every initialized block-scope variable is declared by a statement (lambdas and statement expressions outside function bodies included), and nothing but a `count` list or the thunk's table names a variable that is not. `cargo xtask test` sets it for every compile.
5. **`ExpansionData::count` and `count_form`.** An expanded iterating statement holds the expressions that counted it: `end-expr`, `begin - begin`, `++b`, then `end - begin` (`Difference`), or the `!=` probes (`Compared`), or those and `begin + N` (`ComparedIter`). The order of the entries is specified (spec/ast.md §5.1), and the form is a tag, not the length. Each instantiation has its own list, with the functions it selected.
6. **`Ast::eval_loops(f)`.** For a metafunction specialization whose call iterates a range argument: begin-expr, end-expr, `!=`, `++` and `*` of each loop of the body made for the evaluator. `None` means that no body was made in this unit; an empty list, a body without a loop.

7. and 8. **Lint fixes only.** `fa7b145df` changes tests for clippy. `bb8cca913` moves `locals_made_since` to another file, renames locals and rewraps a comment, for the repository lint on entity comparisons (`cargo test -p xtask`). No behaviour changes; every gate below ran again after them.

`expansion_counting_leaves_no_orphan_literals` is why `begin + N` is held. On commit 1 alone it fails: `expansion compile-time counting left 1 orphan IntegerLiteral(s): [ExprId(805)]` (19 passed, 1 failed, 1 ignored). On the head it passes (20 passed, 0 failed, 1 ignored).

## Public API

- `kiln_ast`: `DeclArena::retire_init`, `DeclArena::var_is_synthesized`, `ExpansionData::{count, count_form}`, `ExpansionCount`, `Ast::eval_loops`, `held::EvalLoop`, `Ast::held_var_faults`, `held::HeldVarFault`
- `kiln_oven`: `SemaBridge::body_done` (provided, does nothing by default)
- `kiln_parse`: `ParseOptions::verify_held_vars`
- `kiln_sema`: `Sema::report_held_var_faults`; `kiln_diag`: `drv_verify_held_vars`

## Answers that change

- `VarData::init` of the variables above is `None`; the variable is no longer `constexpr` and has no evaluation result.
- `Ast::reachable_exprs` and the default-argument lookup walk (`ns_lookup_default_reach`) now also reach the `count` entries and the loops of `eval_loops`; the extents count those of a statement as unwritten.
- Compiled code, diagnostics, dumps and evaluation steps do not change, with one exception: a `template for` over a local `constexpr` tuple-like object does 2 trial evaluations fewer, because the evaluator no longer compiles the abandoned constants.

## Limits

- Selected functions only: no ADL sets, no lookup routes.
- The thunk's table exists where the thunk was built. A module file has no table. An importer that takes a carried result without evaluating could not be made: the evaluation that builds the body changes the AST, and such a result is not carried (spec/modules.md §11.11), so an importer evaluates the call itself. Five module shapes were tried. The two importers in the test (one evaluates again, one only reads the exported constants) both have a thunk and a table of their own, and are pinned.
- Error exits other than those of expansion statements are WP-5633.

## Formats and cost

PCH format 357 (one step for commits 4 to 6; 354 to 356 belong to other packages). No module image step. Measured with release builds, main 15068a2d8 -> bb8cca913, `-fsyntax-only`, C++26, level 22, median of 3:

| Unit | instructions:u | peak KiB |
|---|---|---|
| all headers, libstdc++ | 10659.7M -> 10642.1M (-0.166 %) | 105320 -> 105116 |
| all headers, libc++ | 10162.4M -> 10146.9M (-0.152 %) | 111948 -> 112000 |
| `tests/stress/expansion-iterating-user-iterator.cpp` | 3306.2M -> 3302.9M (-0.100 %) | 56940 -> 57048 |

Slightly fewer instructions; the cause was not looked for. By reading: 5 bytes more per expansion statement before padding, and a list of 4 to 6 ids per iterating one, whatever N is; the expressions themselves were in the arena before.

## Results on the head

Every line ran on `bb8cca913`. (`fa7b145df` had passed lints, the `kiln_sema` and `kiln_driver` unit tests, the dump, step and IR comparisons before; it failed one test of `xtask`, which `bb8cca913` fixes.)

- `cargo fmt --check`, `cargo xtask ci --step lints`, `cargo xtask changelog --check`: pass. `cargo test -p xtask`: 583 passed.
- Unit tests: `kiln_ast` 245, `kiln_oven` 81, `kiln_sema` 251, `kiln_driver` 348 passed (with `format_record` at 357).
- `kiln_driver`: `retired_vars` 7, `pch_snapshot` 54, `written_refs_carry` 171, `written_ref_keys` 37, `modules_bmi` 142, `modules_image_using` 4, `error_node_reachability` 10, `ns_requal` 513 passed and 1 failed (below).
- `kiln_parse`, the whole package: 90 test binaries, 1646 passed, 0 failed, 12 ignored.
- IR at -O0 and diagnostics against main 15068a2d8, x86_64 and aarch64 targets, levels 22 and 19: 0 differences over the 126 `template for` tests (87 give IR for x86_64, 62 for aarch64) and over the 85 tests with a defaulted `<=>` or `==` (53 and 40).
- Evaluation steps, 25 units at both levels: equal, except the tuple case above (4 -> 2 trials, 8 -> 4 steps). `tests/stress/expansion-iterating-user-iterator.cpp` keeps its evaluation and step counts.
- Seven dump kinds (AST, implicit AST, written refs with keys, odr-uses, expression and statement extents, CFG) at levels 22 and 19: 0 differences.
- `KILN_VERIFY_HELD_VARS=1` over the conformance corpus: 0 findings. Level 22 with a debug build: 10554 files, 6430 accepted; three `module.import/import-std-*` files ran into the time limit there and have no finding with a harness build. Level 19 with a harness build: 6387 accepted. With the retiring switched off, the same check reports 73 findings in 21 of 77 `stmt.expand` files (run on commit 4).
- `written_refs` goldens: 683 passed at 22 and with the libc++ 19 headers; module kinds 1 and 2: 51 passed with 1 skipped, and 52 passed. Keys sweep: 674 passed, 9 skipped. Census check with verify: pass. No conformance test is new, so no keys-sweep ceiling is added.
- Conformance corpus, harness build: 11140 tests, 10793 passed, 87 failed, 44 expected failures, 216 skipped. The same 87 fail with the build of main 15068a2d8 on this host: 85 `tests/differential/pp/libcxx*` tests (the token stream differs from the installed clang 22 in the libc++ headers) and the two `lex.phases/lto-two-tu-*-lld-run.cpp` tests (no `lld` on the host).

Two failures on a loaded host, both time limits:
- `ns_requal`: `wp4784_carried_member_and_friend_templates_linear_scaling` went over its wall-time ratio while its steps grew linearly (52048 -> 415698 for 8 times the input). Alone it passes 3 of 3.
- `stmt.expand/iterating-large.cpp` hit the 120 s limit of the test runner with a debug build. Run singly it takes 55 s, and 61 s with a debug build that lacks this change.

## Not run

- The host is x86_64: CI's aarch64 lanes are not covered. The aarch64 IR above comes from `--target=aarch64-unknown-linux-gnu` on x86_64.
- The per-test keys-sweep ceilings exist for aarch64 only and were not checked here.
- The full `cargo xtask ci` was not run as one command; the steps above were run one by one.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
