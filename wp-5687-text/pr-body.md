WP-5687: the start-up facts of a parsed unit, from the same parse

Lands after WP-5584; its head `38dff9d4d` is merged here.

## What it adds

A tool that reads kiln's tree can learn, after the parse and without having asked before it, how each variable of static or thread storage is initialized and destroyed, and in which order kiln starts those that need code.

```rust
run_front_end_unit(argv0, command_line, options, |unit: ParsedUnit<'_, '_>| {
    let digest = read(&unit.front_end());        // the view run_front_end gives
    let facts = unit.into_static_init_facts();   // Result<StaticInitFacts, StartupRefusal>
    (digest, facts)
})
```

- `StaticInitFacts { version, variables, start_order }` is owned and `Send`. `variables` has one row per variable (what `-fkiln-static-init-facts` records). `start_order` lists the variables that need code at start-up, each with its group (`Prioritized(n)`, `Unordered`, `Ordered`, `PerThread`) and whether the object code holds it (`Always`, `IfUsed`, `Undecided`).
- **The call uses the unit up.** Design decision: the unit is consumed, a later read must not compile. Deciding the facts can add constants and implicit special members to the unit, so digest the tree before the call. (Since WP-5584 an object of a trivial default constructor is not evaluated at its declaration; for a unit parsed without the option, the call decides it.) `compile_fail` doc tests show that neither the unit nor a view of it can be read after the call.
- **Diagnostics stay available.** `FrontEndReport` owns every diagnostic in order and is finished after the closure. The call can add one, the fatal "native stack exhausted", after the last of the parse; the answer is then `Err(Errors)` and `unit_end`, which is about the parse, stays `Complete`.
- **It fails closed.** `StartupRefusal` says why a unit has no answer: `NotCxx`, `Prefix`, `CutShort`, `Errors`, `Restored`, `StateGone`. A refusal is never an empty list.
- **One recording.** The call runs the recording the option runs at the end of the parse, on the state kept from it. With the option on nothing is evaluated.
- **One set of rules for the order.** Code generation now takes a variable's group, its priority and whether a discardable one must be emitted from the same functions the list is made with (`kiln_abi::startup`). With `KILN_STATIC_INIT_FACTS=1`, or in a debug build that records the facts, it also compares the order it emits with the list; a difference is an error.

The limits of the order are in the doc comment of `start_order` and in spec/ast.md §25.7: it is kiln's choice where the standard leaves the order open; it is about one unit; an `Unordered` entry is usually in a comdat, so the linker may keep another unit's copy; `IfUsed` is decided by code generation; discardable entries of one priority and thread-local ones stand after the others; imported modules' initializers and `constructor` functions are not listed.

**How to read the order.** It is an order and no place: it names no use that caused an instantiation, and a moved instantiation shows only if it passes another entry. Between two `Unordered` entries the standard promises nothing (except for two inline variables where one is defined before the other in every unit), and in a program of several units the final order depends on the other units too. A variable initialized by a constant is only in `variables`, unless it registers a destructor: then its row says constant and it has an entry, because the registration is code at start-up.

**Example.** Two programs differ only in the name of a namespace, which decides whether a rejected overload candidate instantiates a class first. They start two unordered variables in opposite order and return 50 and 7. The rows of the variables are the same in both; `start_order` differs, and each list is the order of `llvm.global_ctors`. The test has two forms (a candidate function, a candidate template), at C++17 and C++23, levels 22 and 19, with the option on and off. With only one such variable both programs give the same single entry.

## Changed answers

None: over the corpus (10,563 files), IR, AST dump with the facts, diagnostics and exit codes are the base's at level 22 and with `-fclang-compat=19`. No option, diagnostic, dump, IR or file format changes. `StaticDestructors` moved from `kiln_codegen` to `kiln_abi` and is re-exported from its old place.

Public API added: `front_end::{run_front_end_unit, ParsedUnit, StaticInitFacts, VariableStartup, StartEntry, StartPhase, StartEmission, StartupRefusal, STATIC_INIT_FACTS_VERSION}`; `kiln_abi::startup`; `FinishedSema::{is_at_rest, record_static_init_facts}`; `CodegenOptions::check_start_order`.

## Format steps

None: no snapshotted field is added or moved (`format_record` passes), and the module image is not touched. This change records nothing in a file, so a stale file cannot hold a wrong answer of it. Checked all the same with files written by main and read by this head under the same path, at 22 and 19: for a general program, the AST dump with the facts and the IR through a precompiled header, a replayed module and a declaration image are the ones this head's own files give. That is no general property. The facts of an importer are about the importer: they follow from the values it has. A module file of an older kiln gives it other values where WP-5584 changed them, and "refused and computed again" is not the writer's answer. A program aimed at that:

```cpp
// m.cppm
export module m;
extern "C" int puts(const char *);
export constexpr int late(int x);
export extern "C++" inline const double d = late(4);
export constexpr int late(int x) { return x + 1; }
export constexpr int read = __builtin_constant_p(d) ? 3 : 4;
export extern "C++" inline int w = read == 4 ? late(7) : puts("x");
export extern "C++" inline int u = read == 4 ? puts("y") : late(8);
// use.cpp
import m;
int a = w + u;
```

| level | module file written by | `read` in the importer | the inline variable the importer starts |
|---|---|---|---|
| 22 | this head | 4 | `u` (clang 22 too) |
| 22 | main | 3 | `w` |
| 19 | this head | 3 | `w` |
| 19 | main | 3 | `w` |

At level 19 the facts match what kiln emits (it starts `w`), and that differs from clang 19, which starts `u`: in a module unit an `inline` or `static` `const` variable whose initializer uses a function defined later still gets the answer it has on main. Seen, not fixed here: WP-5860. With and without a declaration image alike. The list follows the emitted order in each case (the check of the self-check mode is on), and the build of WP-5584 without this change gives the same output in all of them.

## Cost

x86_64, level 22, release, `perf stat -e instructions:u`, least of 5 (spread of the five at most 0.05 %). Base: WP-5584's head `38dff9d4d`. Head: `7f160e3ff` (the last commit renames a local in a test).

**A parse that does not ask**, `kiln++ -fsyntax-only`, M instructions:

| unit | base | head | peak memory, MiB, base / head |
|---|---|---|---|
| all headers, C++23, libstdc++ | 10,853.6 | +0.01 % | 103.5 / 103.6 |
| all headers, C++23, libc++ | 10,100.3 | -0.01 % | 108.3 / 108.5 |
| a file-system library | 6,578.7 | +0.02 % | 76.8 / 76.7 |
| a pattern-matching tool | 6,066.7 | +0.01 % | 77.0 / 77.4 |
| a test framework in one file | 8,419.7 | +0.02 % | 87.2 / 88.1 |

**The call, apart from the parse**: the library entry with the call, less the same entry without it (M instructions, and % of the parse). Beside it what the option adds to a parse, and the option followed by the call.

| unit | variables | parse | the call | the option | the option, then the call | time of the call, measured under load 78 |
|---|---|---|---|---|---|---|
| all headers, C++23, libstdc++ | 2,760 | 10,854.3 | +15.0 (0.14 %) | +9.2 (0.08 %) | +14.2 (0.13 %) | 10 to 24 ms |
| all headers, C++23, libc++ | 1,516 | 10,100.7 | +9.0 (0.09 %) | +5.1 (0.05 %) | +8.7 (0.09 %) | 6 to 8 ms |
| a file-system library | 1,261 | 6,579.3 | +7.7 (0.12 %) | +4.9 (0.07 %) | +7.2 (0.11 %) | 4 ms |
| a pattern-matching tool | 1,063 | 6,067.4 | +14.5 (0.24 %) | +5.1 (0.08 %) | +13.4 (0.22 %) | 5 to 8 ms |
| a test framework in one file | 884 | 8,423.3 | +15.0 (0.18 %) | +5.1 (0.06 %) | +14.5 (0.17 %) | 6 to 17 ms |

Peak memory of the library modes lies within 1.0 MiB of each other per unit. With the option on, the call only makes the list of the start order. Since WP-5584's `c0dd995e5` a trivially constructed object is decided at the end of the unit: with the call that work is in the call and not in the parse.

**The evaluator's programs (`bench/oven`).** `kiln++ -std=<the program's own> -fsyntax-only <its own //@ args> bench/oven/<file>`, same base and head, least of 5: user instructions change by -0.02 % to +0.25 % on the 29 programs (+0.25 % is 0.2 M of 80 M in `churn-mixed.cpp`; the others are at most +0.04 %), peak memory by -1 to +1 MiB.

<details><summary>Table</summary>

| program | base, M instructions | head | change | base, MiB | head |
|---|---|---|---|---|---|
| `builtins-memcpy.cpp` | 60.0 | 60.0 | +0.00 % | 22 | 23 |
| `builtins-popcount.cpp` | 1360.3 | 1360.3 | +0.00 % | 22 | 22 |
| `builtins-strlen.cpp` | 88.8 | 88.8 | +0.00 % | 22 | 22 |
| `churn-list.cpp` | 390.0 | 390.0 | +0.00 % | 23 | 23 |
| `churn-mixed.cpp` | 80.3 | 80.5 | +0.25 % | 22 | 23 |
| `churn-string.cpp` | 10808.4 | 10808.4 | +0.00 % | 24 | 23 |
| `churn-tree.cpp` | 467.7 | 467.7 | +0.00 % | 23 | 23 |
| `churn-vector.cpp` | 13782.9 | 13782.9 | +0.00 % | 23 | 23 |
| `class-churn.cpp` | 3297.5 | 3297.5 | +0.00 % | 25 | 25 |
| `fib.cpp` | 7.9 | 7.9 | +0.00 % | 22 | 22 |
| `inplace-alloc.cpp` | 2293.0 | 2293.0 | +0.00 % | 36 | 36 |
| `inplace-union.cpp` | 2440.0 | 2440.0 | +0.00 % | 36 | 36 |
| `sieve-nohdr.cpp` | 160.9 | 160.9 | +0.00 % | 22 | 22 |
| `sieve.cpp` | 890.1 | 890.1 | +0.00 % | 34 | 34 |
| `soa.cpp` | 1233.0 | 1233.0 | +0.00 % | 23 | 23 |
| `sort-nohdr.cpp` | 421.2 | 421.3 | +0.02 % | 22 | 23 |
| `sort.cpp` | 2195.3 | 2195.0 | -0.01 % | 42 | 42 |
| `string-view-find-if.cpp` | 9222.7 | 9222.8 | +0.00 % | 43 | 43 |
| `string-view-pairs.cpp` | 9157.4 | 9157.4 | +0.00 % | 41 | 41 |
| `string.cpp` | 2275.2 | 2275.1 | -0.00 % | 40 | 40 |
| `switch-dense.cpp` | 5067.2 | 5067.2 | +0.00 % | 22 | 22 |
| `table-nohdr.cpp` | 894.5 | 894.5 | +0.00 % | 23 | 23 |
| `table.cpp` | 1512.0 | 1511.7 | -0.02 % | 36 | 36 |
| `time-trace.cpp` | 4589.1 | 4589.1 | +0.00 % | 22 | 22 |
| `trial-rollback.cpp` | 767.3 | 767.3 | +0.00 % | 22 | 23 |
| `vector-alloc.cpp` | 7368.8 | 7368.6 | -0.00 % | 50 | 50 |
| `virtual-dispatch.cpp` | 263.9 | 264.0 | +0.04 % | 23 | 24 |
| `wide-struct-read.cpp` | 6949.6 | 6949.6 | +0.00 % | 40 | 41 |
| `wide-struct-store.cpp` | 1898.7 | 1898.7 | +0.00 % | 44 | 44 |

</details>

## Gates

x86_64 Linux. Not run here: the aarch64 lanes. WP-5584's `38dff9d4d` is the base of every comparison. `839b81fcd` differs from `7f160e3ff` by the name of a local in `tests/startup_facts.rs`, so a release binary of `7f160e3ff` is the head's product code.

| gate | commit | result |
|---|---|---|
| `cargo test -p kiln_driver --lib` (`format_record` in it) | `839b81fcd` | 368 passed, 4 ignored |
| `cargo test -p kiln_driver --test startup_facts --test static_init_facts` | `7f160e3ff` | 13 and 12 passed |
| `cargo xtask ci --step lints`; `xtask changelog --check` | `839b81fcd` | pass |
| `cargo test -p xtask` | `839b81fcd` | 583 passed, 1 ignored |
| IR, AST dump with the facts, diagnostics, exit code against the base, level 22 / `-fclang-compat=19`, 10,563 corpus files, each at its test's own standard (C++26 without one) and arguments | `7f160e3ff` | 0 differences, no file without a result: 5,798 / 5,751 files compile to IR, the others give the same errors |
| the order check (`KILN_STATIC_INIT_FACTS=1`) over the same files | `7f160e3ff` | 0 errors |
| the call against the option on trivially constructed objects: plain, array, nested, union, inline, `thread_local`, local, static member and variable of a template (15 variables in one program); a module's inline ones in its importer, from the module's text and from its declaration image; at 22 and 19 | `7f160e3ff` | equal in all |
| the order check and IR against the base on three programs of attributes, templates and temporaries, `-O0` / `-O2`, with and without static destructors, 22 / 19 | `7f160e3ff` | 24 of 24 equal |
| files written by main `69eb598d4`, read under the same path (precompiled header, module, declaration image; dump and IR; 22 / 19) | `7f160e3ff` | 0 differences in 12 |

To run after the merge of WP-5584's final head: `kiln_driver` whole, `kiln_entry_cost`, the rest of the workspace, conformance, codegen, differential and stress tests at 22 and 19 with the order check on, the new tests with another `char` and target, the call against the option over the corpus with the number of trivially constructed objects.

