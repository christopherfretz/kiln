Decide automatic `const` locals at their declaration (WP-5606)

`constexpr int f(int); int g() { const int v = f(0); return v; }` with `f` defined further down stored the compile-time value of the later `f`. clang and GCC decide such a variable where it is declared (in a template: where it is instantiated), so `v` is initialized at run time. kiln decided it again at each use and once more at the end of the unit.

Lands after WP-5584 (static and thread storage; the code generator honours a recorded "not constant"). This branch contains its head `5493cb8a3`; only the commits of WP-5606 are new here.

## What changes
- An automatic `const` integral or enumeration variable, or an automatic reference, gets its verdict at its declaration, once per instantiation, and keeps it. An evaluation ended by a host call or a limit gives no verdict: each use decides, as before.
- A variable that is not constant there is folded once more at the declaration, outside a constant context (as clang allows). When that fails too it is final (`VarSpec::is_init_final`, through WP-5584's `settle_dynamic_init`): code generation calls the function and no read evaluates the initializer again.
- Why the second fold is needed: the two differ in context, not in what is defined. `const int v = __builtin_is_constant_evaluated() ? x : 9;` is not a constant initializer, yet clang and kiln store its 9. Only the second fold tells this variable from one that must be computed at run time; without it the variable could not be marked final, and a later definition would decide again.
- An offset into an array whose bound comes later (`extern int a[]; long g() { const long v = &a[2] - &a[0]; return v; } int a[4] = {...};`) is not marked final (WP-5584's rule for WP-4443). It is still stored as the constant 2, as in clang and on main; `tests/codegen/late_definition_locals.cpp` pins its IR.

## Changed answers
- Run-time values: `crates/kiln_driver/tests/late_definition_locals/programs.txt` holds 132 programs with the answer clang 22 and clang 19 give. kiln gives it for all but `x_bcp` (WP-5620); the test pins both answers for that one.
- Against main, 76 of the 132 programs change at `-O0` and 68 at `-O2`, the same ones at both levels; against WP-5584 alone 69 and 61. Of these 69 and 61 (62 and 54) give the oracles' exit code instead of another (`m_cap` and `m_ref` because a lambda now captures the variable), and 7 that both clangs reject are now rejected (after an instantiation that defines a friend: `static_assert`, template argument, `case`, `constexpr` initializer, narrowing, a lambda without a capture, a local class).
- IR and diagnostics of existing code: no change on the test corpus (11270 files), the all-headers units and 137 LLVM Support files, each at `-fclang-compat=22` and `19`.

- An initializer that clang does not call constant at a level follows WP-5584's rule: infinity and NaN at both levels, an enumeration value out of range at 22 only. 220 programs (the value from a later function, from the variable's own initializer, or from a `const` variable it reads) give clang's exit code and clang's number of dynamic initializers at 22 and 19; eight are in `late_definition_locals.rs`.

## Not in this PR (one program each in `spec/ast.md` §9.2 or the test list)
- `const` aggregates, `const double`, `const` pointers and a call with no variable: known IR differences, the value is right.
- A variable whose function clang emits after the later definition (inline function, instantiation, lambda, or inside a namespace that is still open) and whose body asks for no constant: clang stores the run-time value, kiln calls. Same value.
- In a module's importer and through a precompiled header the value of `v` is the run-time one, as clang's (tested as automatic and static, at 22 and 19, `-O0` and `-O2`). Only `__builtin_constant_p(v)` at `-O0` differs: both clangs fold again there with the whole module visible (true), kiln answers as in the text (false).
- With the opt-in `-fkiln-bmi-image`, a function template instantiated inside the module gives the importer's answer: the image does not carry the module's instantiation, so the importer makes its own with the later definitions visible. `t<int>()` is 30 where both clangs, and kiln without the option, give 55. Main and WP-5584 do the same, also for `static const int v`. Named in `spec/ast.md` §29.8 and pinned in `late_definition_locals.rs`. Functions that are not templates are right through an image; `__builtin_constant_p(v)` at `-O0` is true there, as clang's.
- `__builtin_constant_p(f(0))`: WP-5620. Static and thread storage: WP-5584.

## Public API delta
- `kiln_ast`: `init_verdict::InitVerdict` (`Pattern`, `None`, `NotConstant`, `Constant`; `name()`), `Ast::init_verdict`, `Ast::is_in_template_pattern`, `DumpOptions::verdicts`.
- `kiln_oven`: `DeclaredInit`, `Oven::declared_init`.
- Driver: `-fdump-ast=verdicts`. Default dumps do not change.

## Stored words and key bytes for an existing unit
- Automatic `const` integral / enumeration variable, automatic reference (also the holding variable of a tuple-like binding): the existing evaluation state is `Value` or `NotConstant` where it was "not evaluated". A `NotConstant` one whose fallback fold fails also gets the existing bit 24 (`is_init_final`): carried in a precompiled header, masked out of a module image.
- Fact word, destruction word, static and thread variables, other locals: none.
- Written keys: none (census equal to main's). Layout of a PCH or an image: unchanged (`format_record` passes with the record unchanged).

**A file written by an older build keeps the old answer until WP-5749**, which records the build in every stored file. There is no step for it here. Program: `constexpr int f(int); inline int g() { const int v = f(0); return v; } constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }` in a header or a module, with `g()` called by the user of the file; 55 is right. Read by this branch, writer and reader started under the same path, at 22 and 19, `-O0` and `-O2`:

| Written by | precompiled header | replayed module | declaration image (`-fkiln-bmi-image`) |
|---|---|---|---|
| WP-5584 | **30** (accepted) | 55 | **30** (accepted) |
| main | 55 (refused by WP-5584's `static initialization verdicts`) | 55 | 55 (refused, version 225) |
| this branch | 55 | 55 | 55 |

The same holds for an enumeration variable, a reference and a captured variable.

## Cost
Instructions / peak memory, median of 3 interleaved runs, one build profile on all sides. "Against WP-5584" is this package's own share.

| Unit | against main | against WP-5584 |
|---|---|---|
| all libstdc++ headers, `-fsyntax-only` | +0.07 % / +0.1 % | +0.06 % / -0.6 % |
| all libstdc++ headers, `-S` | -0.00 % / +0.7 % | -0.02 % / -0.7 % |
| all libc++ headers, `-fsyntax-only` | +0.03 % / -0.3 % | +0.03 % / -0.4 % |
| all libc++ headers, `-S` | +0.02 % / -0.4 % | +0.01 % / -0.4 % |
| `frontend/reflection-mangle`, `-fsyntax-only` | +0.30 % / -0.8 % | +0.04 % / +0.8 % |
| `frontend/reflection-mangle`, `-S` | +0.24 % / +1.4 % | +0.12 % / -1.3 % |
| `frontend/virtual-dtor-chain`, `-fsyntax-only` | +6.35 % / +5.8 % | +0.07 % / -1.4 % |
| `frontend/virtual-dtor-chain`, `-S` | -0.45 % / -0.3 % | -0.00 % / +0.3 % |

Peak memory varies by about 1 % between runs (the preprocessor-only control: +1.3 % and -0.8 %). The +6.35 % of `virtual-dtor-chain` with `-fsyntax-only` against main comes from WP-5584; this package's own part is +0.07 %.

A verdict is computed once: an expensive constant initializer costs one evaluation from declaration to code. One that is not constant costs two (the verdict and the second fold, see above). Measured on an automatic variable, `int g() { const int v = f(100000); return v + 1; }` with `f` a loop that ends by reading a non-constant `x`; one evaluation is 100005 steps (the smallest `-fconstexpr-steps` that accepts it), and the number of evaluations is the instruction count above an empty unit divided by one evaluation's:

- automatic: `-fsyntax-only` main 1, WP-5584 1, this branch 2; `-O0 -S` main 5, WP-5584 5, this branch 2.
- for comparison, a `static` local and a namespace-scope variable with the same initializer, both decided by WP-5584: `-fsyntax-only` 1, 2, 2; `-O0 -S` 4, 2, 2.

## Gates
PENDING: these are the numbers on WP-5584's first commit; every gate runs once more on the final head.
- `cargo xtask ci --step lints`: rc 0. `cargo test -p xtask`: 583 passed.
- `kiln_driver` `--lib` (with `format_record`): 348 passed. `written_refs_carry`, `pch_snapshot`: 225 passed. `late_definition_locals`: 8 passed.
- `kiln_codegen`: 188 passed in 20 binaries; `ir_vs_clang` with `KILN_ORACLE=22` and `19`: 10 passed each. `kiln_sema`: 412 passed in 18 binaries. `kiln_parse`: 1641 passed in 90 binaries. `kiln_ast` `--lib` and `dump`, `kiln_oven` `--lib`: rc 0.
- Conformance at 22: 10249 passed, 2 failed (`lto-two-tu-{full,thin}-lld-run`: no `lld` on this host, main fails both); at 19: 10053 passed, 0 failed.
- `expr.const` with clang 22: 323 passed, 0 failed; with clang 19: 300 passed, 0 failed.
- `written_refs` goldens: 683 passed; `--bmi-kind 1`: 51 passed, 1 skipped; `--bmi-kind 2`: 52 passed.
- `--written-ref-keys-sweep` of the whole conformance corpus: 9808 passed, 0 failed, all census lines equal to main's. No `[aarch64]` ceiling line is needed: `late-definition-local-run` counts none, `late-definition-local-errors` does not compile and has no count.
- `--pch-diff snapshot`: 1486 passed. `--pch-diff replay`: 1485 passed, 1 failed (`basic.lookup.argdep/p3-meta-info-std-meta-ambiguous`, the order of two notes; main fails it too).
- `tests/differential`, `tests/stress`: 223 passed, 85 failed, the same 85 as main on this host.
- Exposure, with a throwaway counter in code generation, on the all-headers units (C++17, 20, 23; libstdc++ and libc++) and 137 LLVM Support files at both levels: of 25358 variables settled as not constant, none folds with the definitions at the end of the unit. (24 further lines are two `constexpr` pattern variables of dependent type in libc++'s `sort.h`, which this change does not settle.)

## Not run
- This host is x86_64: the aarch64 lanes, aarch64-gated goldens and the keys-sweep ratchet (it has only an `[aarch64]` section) were not run.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
