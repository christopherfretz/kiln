# WP-5804: the verdict on an initializer is taken once, at its declaration, and is final (draft of the PR body)

Lands after WP-5584 (this branch contains it).

An earlier state of this branch (a2df144da) accepted and computed wrongly at level 22: an automatic `const` whose initializer relied on an out-of-range enumeration value was usable in constant expressions, where main and clang 22 reject it, and a read through a pointer to it gave another value than clang's. The rule that the fix restores: an automatic `const` now follows the rule the static variables already have, so at level 22 an initializer that relied on an out-of-range enumeration value is not a constant. Test: `static_init_rejected::automatic` (14 values, 6 checks and 11 sibling forms at 22 and 19; it says which of them fail on a2df144da).

## The defect
Whether a variable is constant-initialized depended on which analysis read it first. In

    int run() { return 7; }
    extern const int v;
    static const int m = v + 1;
    // text between: nothing, or a read of m
    extern const int v = 4;
    int k = __builtin_constant_p(m) ? 6 : run();
    int main() { return k; }

(`kiln++ -std=c++20 a.cpp && ./a.out`) main gives 6 when nothing evaluated `m` before `v` was defined, and 7 when something did: `int h() { return m + 1; }` gives 7, and 6 with `-w`, `-Wno-everything` or `-Wno-integer-overflow`; the same header read with `-isystem` gives another answer than with `-I`.

## The rule
The verdict on a variable's initializer is taken where the variable is declared (an instantiation: where it is instantiated) and is final. Not constant there: never usable in constant expressions later, never evaluated again. If it folds there without another such variable (`1.0 / 0.0`), it keeps that value and stays static data. That is [expr.const] (the initializing declaration decides) and what g++ 13, 14 and 16.1 do. clang 19 and 22 evaluate again until something has asked and failed, and fold again where they emit the variable: one entry in docs/status/deviations.md, with the program.

The rule also covers a default member initializer that calls a function defined later: `constexpr int e(); struct G { int f = e(); }; static const G a{}; constexpr int e() { return 7; } static_assert(__builtin_constant_p(a.f));` (`-std=c++20`) is rejected at 22 and 19, as by clang 22, clang 19 and g++ 14; main accepts it. With `e` defined first it stays accepted, as in clang (g++ 14 rejects that too; test `a_member_initializer_that_calls_a_later_function`).

A step, depth or memory limit reached at the declaration is a verdict too. Only a host call that a silent evaluation refuses gives none.

## Changed answers
- `m` above: 7 for every text, option set, header kind and level (tests `final_verdict.rs`: 10 texts x 10 option sets x 2 levels, and the same as a system header).
- A variable whose initializer folds only with a definition that comes later in its namespace or unit is started at run time, as in g++; clang has the value as data. In the 307 programs of `late_definition_init` 87 variables in 61 programs start where clang has data; g++ 14 and 16.1 start them too (table below). In the conformance corpus: 12 variables, all in one test (static_init_late_definition.cpp), none in a standard header.
- A `constexpr` function that can never be constant because it reads such a variable is diagnosed before C++23, as clang does (`-Wno-invalid-constexpr`). Own commit.
- The recorded word of a variable whose initializer stops at a limit is `dynamic` (was `not-evaluated(step-limit)` and so on).

### The variables kiln starts and clang has as data
61 programs of `late_definition_init` (59 that WP-5584 gave clang's data, 2 where it already started another variable), 87 variables. g++ 14 and 16.1 start the variables of all 61. One program per compiler run, `-std=c++20 -w`, levels 22 and 19.

    | form | variables | example program |
    | namespace scope or static data member, not a template: plain, `const`, `static`, `inline`, structured binding | 44 | block_01, r15_late_extern_const_static |
    | the same, `thread_local` | 2 | block_04 (`t`) |
    | static data member of a class template, variable template | 2 | block_12 |
    | block-scope `static` of a function, a member function, a lambda | 10 | h08_inline_fn_static |
    | the same, `thread_local` | 1 | block_15 (`h()::v`) |
    | block-scope `static` of a function template, a member of a class template, a lambda in a template | 24 | h04_tmpl_static |
    | the same, `thread_local` | 4 | h05_tmpl_thread_local |

Both answers are allowed in every row, for one reason. The initializer calls a constexpr function that is not defined yet, or reads a `const` variable that has no initializer yet, so it is not a constant expression where the variable is declared, and the variable is not constant-initialized ([expr.const.init]/4, /5; [expr.const] before C++26). Then:

- [basic.start.static]/2: without constant initialization the variable is zero-initialized and "all other initialization is dynamic initialization": a start at run time is the default.
- [basic.start.static]/3 permits the static form for any variable with static or thread storage duration, "even if such initialization is not required to be done statically", if the value is the one the dynamic initialization gives and no other such object changes. That is clang's answer; the clause does not ask for it.
- Block scope: [stmt.dcl]/3 performs the dynamic initialization the first time control passes through the declaration; /3 of [basic.start.static] covers these variables too.
- Function templates and members of class templates: the end of the unit is a point of instantiation as well ([temp.point]/7), where the called function is defined. Two points that give different meanings make the program ill-formed, no diagnostic required, so that point does not require static initialization either.
- An initializer that runs earlier can see the zero ([basic.start.static]/3, note 2: "it is unspecified"). One program shows it, late_const_not_asked: exit 0 as with g++, 6 with clang. In the other 60 the exit code is clang's.

`__builtin_constant_p` is an extension; what it says about such a variable follows [expr.const.init]/7: not constant-initialized, so not usable in constant expressions, at any later point.

## Existing tests whose setup or expectation changed
Compilers: the test's program as a source file, `-std=c++20 -w` (row 6: `-std=c++23` too), one per run. Rows 2 and 3 count evaluation steps, which no other compiler shows.

    | test | old | new | clang 22 / 19 |
    | const_locals_meta_const_eval | 1302, 1301 | the same; the value is now recorded at the declaration, not set by the test | 1302, 1301 / the same |
    | const_local_loop_caching_static_bytes_and_steps | at least 200 steps; 39863, 4006100 | fewer than 200; the same values | the same values / the same |
    | const_local_trial_budget_accounting_and_limit | no value within 600 steps; the first fold takes at least 400 | 79800 within 600 steps; fewer than 50 | reject at `-fconstexpr-steps=600` / reject (see below) |
    | const_local_nesting_limit_does_not_poison_shallow_context, now const_chain_is_folded_at_its_declarations | a read through 512 variables gives no value | 13 | 17 / 17; main, the base and g++ 14 run it with 13 |
    | const_local_interacts_cleanly_with_try_fold_checked | 19: 99, 22: 7 | the same; each level parses its own unit | 7 / 99 |
    | leaf_fast_path_and_memo_and_global_cache | C++20; two flags at 22 | C++23, because at C++20 level 22 rejects the text; one flag at 22 (lax read) | 22 rejects the C++20 text with the same error, and the `static_assert` on the value; 19 accepts; both run it with 5 5 10, as here |
    | inventoried_non_constant_ops_lax_reads_and_extensions | two flags for `d_oob` at 22 | one (lax read) | both reject the `static_assert` on it; the value is 5, as here |

Row 3 is a difference a user can see:

    constexpr int work(int n) { int s = 0; for (int i = 0; i < n; ++i) s += i; return s; }
    constexpr int with_expensive_const() { const int c = work(400); return c; }
    constexpr int spend_then_const() { int pre = work(300); return pre * 0 + with_expensive_const(); }
    constexpr int k = spend_then_const();

`kiln++ -std=c++20 -w -fconstexpr-steps=600 -fsyntax-only a.cpp`: main, the base, clang 22 and clang 19 reject it; this branch accepts it, because `c` was evaluated once at its declaration and its steps no longer count against the caller. Main already does this for `constexpr int c`. The rule: the steps of the initializer of a `const` local are counted once, at its declaration, as for `constexpr` locals. It changes no value (39863, 4006100 and 79800 as on main and in clang), and a program is only accepted, never rejected, by it. How many steps an evaluation takes is an implementation quantity ([implimits]).

The other tests whose expectation follows the rule itself (answers of the compilers: "The variables kiln starts and clang has as data" above):

    | test | old | new |
    | late_definition_init/table.txt | the recorded words of clang's static data | `dynamic` for the variables started now |
    | late_definition_init::asked_by_a_warning, replaced by final_verdict::no_option_and_no_read_changes_the_verdict and a_checked_read_is_rejected_with_every_option | `k` is 0 at first, 6 with `-w` or in a system header; `constinit` accepted with `-w` | started, 7, and rejected, with every option |
    | late_definition_init::module_units | 55 as data for the forms clang emits at the end of the unit | started, as outside a module |
    | static_init_facts::failed_evaluation_is_not_evaluated, now a_limit_is_a_verdict | `not-evaluated(step-limit)`, `(depth-limit)` | `dynamic`; the memory limit added |
    | static_init_evaluations::once_per_instantiation | a static local that is not constant: evaluated once without code generation | twice |
    | modules_bmi::constants_from_before_the_declaration_verdict_are_recomputed | 3 after a replay | 4, clang's |
    | codegen/static_init_late_definition.cpp | also held forms that clang emits later | those are in table.txt with both answers |

pch_snapshot::old_static_init_verdicts_replay and modules_bmi::old_evaluation_policies_recompute_capsule_constants only got more old versions to refuse.

## The limit on nested evaluations (512)
A read of the last of 600 variables, each initialized from the one before, was counted at every place where the evaluator applies the limit, levels 22 and 19, `-std=c++20 -w -ftemplate-depth=4000`:

- 34 chains in one file (static members of class templates, variable templates, `const`, `constexpr`, references, classes, arrays, locals, `extern const` defined in reverse order): none reaches it. Each variable is folded where it is declared, from the one before.
- 13 chains in a header, read as text, through a precompiled header, a module file and a declaration image: only the declaration image reaches it, for `constexpr` objects of class type and array type and for references. An image does not hold those values (WP-5857), so its importer evaluates the chain. In 4 of the 13 (`const` objects of class and array type, pointers) the module file has no image, so they say nothing about it.

That is what the code is still for, and the test: `a_chain_past_the_nesting_limit_leaves_its_members_constant` (600 `constexpr` class objects, each reading the next one twice). It fails at both levels if the evaluator keeps the variables of a read that was cut off at the limit. The existing `nesting_limit_binary_dag_is_linear` passes but no longer reaches the limit (0 hits counted). There `__builtin_constant_p(c0.x)` is 0 with the image and 1 without it, and `static_assert(c0.x == 601)` fails with the image only. The `static_assert` fails on main too. The initializer `int k = c0.x;` of the importer is data on main and start-up code with the same value, 601, on the WP-5584 base and here. WP-5857 removes the cause.

## Main's fault with limits (fixed here)
A module file or declaration image written under one constant-evaluation limit and imported under another gives the writer's constants. Smallest program:

    // m.cppm
    export module m;
    export constexpr int f(int n) { int s = 0; for (int i = 0; i < n; ++i) s += i & 1; return s * 0 + 3; }
    export inline const int m = f(100000);
    export constexpr int a = __builtin_constant_p(m) ? 6 : 7;
    // u.cpp
    import m;
    int r[a];

`kiln++ -std=c++20 -fconstexpr-steps=20000 --precompile m.cppm -o m.pcm`, then `kiln++ -std=c++20 -S -emit-llvm -o - -fmodule-file=m=m.pcm u.cpp`: `r` has 7 elements on main, 6 as text. Now the limits (steps, with `-fconstexpr-ops-limit=`; depth; memory) are one named field of the module file. If they differ, the stored constants and the image are dropped and the source in the file is replayed; `-v` says so. Equal limits still use the image (asserted by the test).

    | what the importer has on main | module | image |
    | written low, read with the default | the writer's constants, other verdicts taken again | constants only are the writer's |
    | written with the default, read low | the writer's constants, other verdicts taken again | everything is the writer's |

## Seen, not fixed
- WP-5857, not corrected in the declaration image (`-fkiln-bmi-kind=2 -fkiln-bmi-image`): the image does not hold the value of a constant of class or array type, so its importer evaluates the initializer again, with what it has declared by then. With

      // m.cppm
      export module m;
      export extern "C++" extern const int v;
      export struct S { int x; };
      export inline const S s = {__builtin_constant_p(v) ? 1 : 3};
      export inline const int a[1] = {__builtin_constant_p(v) ? 1 : 3};
      export inline const int i = __builtin_constant_p(v) ? 1 : 3;

  and `extern const int v = 4;` in the importer, 3 is right for all three. Values are class, array, scalar; levels 22 and 19 are alike:

      | importer defines `v` | file | main | WP-5584 and this branch |
      | after the import | text, precompiled header, module file | 1 1 3 | 3 3 3 |
      | after the import | declaration image | 1 1 3 | 1 1 3 |

  Main has the wrong class and array in every kind of file; WP-5584 corrects three of the four. Pinned as it is in `a_class_or_an_array_from_an_image_is_evaluated_again`.
- WP-5896, not corrected in any module file, same on main: an importer that defines `v` BEFORE the import gets 1 1 1, for the scalar too, without any module option (g++ 16.1 gives 3 3 3, clang 1 1 3). The importer replays the module's source, its `v` is a redeclaration of the importer's variable, and the evaluation sees that definition. Pinned in `a_definition_before_the_import_is_seen_by_the_module`.
- WP-5683: a class object initialized through a constructor and a reference still keep the value of the constant evaluation where clang folds outside a constant context. Changed here at level 22 only: with an out-of-range enumeration value (`L o((double)E(5) + W);`) the object has clang's value.
- WP-5683, structured bindings: the object of a tuple-like binding whose `get` returns `1. / 0. > 0 ? (__builtin_is_constant_evaluated() ? 1000 : 5000) : 0` keeps 1000, and `constexpr int k = b;` is accepted; clang rejects it and has 5000. Pinned in `a_binding_keeps_the_value_of_the_constant_evaluation`.
- At level 22 a class whose static member's in-class initializer is not constant gives a second error ("never produces a constant expression") for a member function that returns it; clang gives one. Same on main.

- WP-5951: a function body from a declaration image calls an implicitly `noexcept` destructor as if it could throw; same on main. `export void g(int); export struct T { int id; constexpr T(int i) : id(i) {} constexpr ~T() { g(id); } }; export inline int f() { T t(1); g(2); return t.id; }`, imported with `-std=c++23 -fkiln-bmi-image`: an `invoke` of `~T` and a landing pad, a plain call when the source is replayed. The program behaves the same.

## The conformance corpus against main
Each file with its own arguments, `-S -emit-llvm`, C++26 unless the file names a standard. Level 22 with `-Weverything`: 11,861 files, 11,842 the same, 16 differ, 3 without a result (main and this branch alike do not end within the limit: stress/redecl-chain-65536, stress/using-virtual-lattice-deep, stress/virtual-lattice-deep). Every difference:

    | file | changed by | what |
    | codegen/static_init_late_definition.cpp | WP-5584 | variables of the file get their verdict at the declaration; the file also compared four variables this branch starts, now pinned in table.txt |
    | dcl.constexpr/never-constant-late-definition-cxx20.cpp | this branch | its own new test: the error clang gives. The only new error in the corpus |
    | expr.const/is-constant-evaluated-failed-constant-init.cpp | this branch | the temporary of `const int &cr` is data (7), was 0 and a store; clang 22 and 19 have 7 |
    | meta.reflection.extract/references-gcc.cpp, references-run.cpp | both | WP-5584: `n1`, `n2` are constant data. This branch: a dead `store ptr null` before a reference is bound is gone; exit 63 before and after |
    | expr.const/unknown-bound-array-arithmetic-errors.cpp | WP-5584 | one more error, for `unrelated`; clang 22 and 19 give it |
    | expr.const/unknown-bound-array-arithmetic.cpp | WP-5584 | main rejects it, clang does not |
    | temp.inst/shared-name-late-definition.cpp | WP-5584 | more instantiation notes |
    | driver.crash/ice-codegen, -no-crash-diagnostics, -oven, -parse, -preprocess, -sema; expr.cond/complex-binary-conditional-ir, unreachable-code-complex-omitted-operand | none | the commit id and temporary file names in the text of a crash main has too |

Level 19 (`-fclang-compat=19`, no warning option): 11,861 files, 11,843 the same, 16 differ, 2 without a result (stress/redecl-chain-65536, stress/using-virtual-lattice-deep). 15 of them are rows of the table above, each with the same cause; the 16th is ext.gnu.compound.literal/namespace-scope-diagnostics.cpp, a crash main has too (commit id and temporary file names). expr.cond/complex-binary-conditional-ir.cpp does not differ here.

An automatic `const` variable that relied on an out-of-range enumeration value is not constant at level 22, as on main and in clang 22 (`static_init_rejected::automatic`, 14 values and 6 checks): 100 programs of 10 forms and 5 uses, `-std=c++20 -w` at -O0 and -O2, and 200 constant-expression checks of 10 forms and 10 initializers differ from the WP-5584 base in no cell except four that now have clang's value (7, was 99: a read through a pointer to the variable). In four cells clang 22 rejects the program (out-of-range value in both branches: never constant) and main and this branch run it. In two checks at level 19 (`constexpr` function, direct cast) clang 19 rejects what main and this branch accept.

Both levels were run on c5cef9989, before the correction of automatic variables with an out-of-range enumeration value; no corpus file showed that fault. Repeated on the head: AWAITED.

## Module files that lose their declaration image
Each header of five libraries (libstdc++ 13, 14, 16.1, libc++ 19, 22) in the global module fragment and in the purview, 870 units: the number of images is the same as on the WP-5584 base in all ten sets (0 for libstdc++; 1 and 18 for libc++ 19; 1 and 16 for libc++ 22). Limits of this count: a unit with a global module fragment and a header unit have no image at all, and most purview units are refused one for another reason first (a trait keyword, an expression annotation).
The corpus: every file wrapped into the purview of a module, and every module unit without a global module fragment, `-w -fkiln-bmi-kind=2 -fkiln-bmi-image`. Units with an image:

    | level | | units | main | base | this branch |
    | 22 | module units | 346 | 194 | 194 | 194 |
    | 22 | wrapped files | 11,770 | 3,088 | 3,089 | 3,075 |
    | 19 | module units | 346 | 195 | 195 | 195 |
    | 19 | wrapped files | 11,770 | 3,063 | 3,064 | 3,051 |

14 files lose their image at 22 and 13 at 19: codegen/abi_decls.cpp keeps it there, because its function addresses cast to `void *` are constants at level 19, as in clang 19. The one more on the base is expr.const/unknown-bound-array-arithmetic.cpp, which main rejects. ext.gnu.builtins/library-strlen-fold-run.cpp has no image on main either, and only gives this reason in place of another.

Units by the first reason of the writer, level 22, all 12,116 units (wrapped files and module units):

    | reason | main | base | this branch |
    | rejected as a module | 5226 | 5225 | 5225 |
    | image | 3282 | 3283 | 3269 |
    | no result | 51 | 51 | 51 |
    | a declaration named `main` at global scope | 1414 | 1414 | 1413 |
    | a folded initializer whose value the image does not carry | 0 | 0 | 15 |
    | a specialization of a class template with a bit-field or a default member initializer | 194 | 194 | 194 |
    | a trait keyword reverted to an identifier | 142 | 142 | 142 |
    | a template specialization: an explicit instantiation definition | 137 | 137 | 137 |
    | a written name of a declaration the image does not carry | 137 | 137 | 137 |
    | an implicit declaration that is not a special member | 111 | 111 | 111 |
    | an explicit specialization of a member of a class template specialization | 80 | 80 | 80 |
    | an explicit instantiation in an unsupported scope | 63 | 63 | 63 |
    | a lambda expression in a type | 61 | 61 | 61 |
    | 113 other reasons, each the same in the three columns | 1218 | 1218 | 1218 |

"No result": 4 units ran into the time limit; in the other 47 the compiler was ended by a signal. 26 of the 51 were run again on the three compilers: a stack overflow in all three, so it is not from this branch; the other 25 were not run again. One of them was tried by flags: the overflow comes only with the counting option `-fkiln-bmi-image-census=all`. The table of images above counts these 47 as without an image, in all three columns, so whether one of them loses its image here is NOT KNOWN (to be counted without that option). Behind other reasons the writer names this one for more variables: 58 in 35 files. In 15 of the 35 it is the first reason, 15 are rejected as a module, and 5 have another reason first. All 58 fall under the rule below; the `constexpr` variables among them are in rejected files. Level 19: AWAITED.

    | file | what the image does not hold |
    | codegen/abi_decls.cpp | `void *table[]` |
    | codegen/fnptr_cast_const_init.cpp | `p1`, `p2`, `p4`, `arr`, `h`, `const auto p5`: function addresses |
    | codegen/ptr_cast_static_init.cpp | `p1`, `p2`, `i1`, `t`: object addresses |
    | codegen/vector_const_fold.cpp | `gv`, `gadd`, `gfv`, `gbv`, `g3`: vectors |
    | conv.fctptr/gnu-noreturn-implicit-only.cpp | `nfp e`: a function address |
    | ext.gnu.builtins/library-strlen-fold-ir.cpp | `const char *global_chr`: an object address |
    | basic.def.odr/potential-results-lambda-ir.cpp, class.copy.assign/constexpr-implicit-array-members.cpp, expr.add/constexpr-zero-size-member.cpp, expr.mptr.oper/constexpr-access.cpp, expr.new/churn-mixed.cpp, expr.type.conv/p0849-probe.cpp, over.ref/arrow-template.cpp, stmt.ranged/p2718-exits-constexpr.cpp | a `const` local of class, array or pointer type in a function body |

### A limit of this change: folded values an image does not hold (WP-5946)
The rule: a variable that is not usable in constant expressions, but whose initializer folds, has that value from its declaration on. An image holds only integers, enumerators, `bool`, floating and null values. With any other value the writer refuses the image: "a folded initializer whose value the image does not carry". Main and the WP-5584 base write an image for every form below. One module per run, `-std=c++20 -w -v -fkiln-bmi-kind=2 -fkiln-bmi-image m.cppm --precompile -o m.pcm`; levels 22 and 19 are alike unless a row says otherwise.

    | the image is lost | forms |
    | a `const`, not `constexpr`, local that folds, in an `inline`, `constexpr` or `consteval` function, a `constexpr` member, a member defined `inline` outside its class, or a lambda that initializes an inline variable | class, union, array, lambda object, vector, structured binding (`const auto [a, b] = S{1, 2};`), pointer to an object or function, pointer to a member, integer that holds an address (`const long c = (long)&g;`) |
    | a variable at namespace scope, inline or not, `const` or not; an inline static data member; a `static` local of an `inline` function | an address after a cast to another pointer type (`char *c = (char *)&g;`), an integer that holds an address, a pointer made from an integer (`int *c = (int *)16;`); an address that a library function returns (`const char *p = strchr(h, 'l');`); a class or array of which one element folds but is no constant expression (`T t = {(long)&g};`, `int a[2] = {1, 1. / 0. > 0};`); at level 22 only: a function address cast to `void *` (a constant at 19, as in clang 19) |
    | a vector at namespace scope, or a `static` local of an `inline` function | copied or computed from a `const` vector (`V b = a;`) |

    | the image is kept |
    | `const` locals with an integer, enumerator, `bool`, floating (also `long double`, `__int128`, `_Complex`) or null value |
    | `constexpr` locals; automatic locals that are not `const`; a local whose initializer does not fold (`const int c[2] = {i, 2};`) |
    | functions that are not inline; members defined in the class that are not `constexpr`; function templates and members of class templates |
    | at namespace scope: an address without a cast (`int *c = &g;`), an arithmetic value that only folds (`int a = 1. / 0. > 0;`), and constant class, array, string and member-pointer values, `V b = {1, 2, 3, 4};` |

Test: `a_folded_value_that_an_image_does_not_hold`, one module for each kind of refused value and four that keep the image, each with its answer at 22 and at 19, and the reason text.

The result is the same: the importer replays the source that the file holds. Checked on the 14 files above at 22 and 19: the module written and imported by main, the base and this branch, with an importer that uses its functions and variables. The module's own code is the same in all 14. The importer's code is the same as main's in 13 (abi_decls keeps its image at 19). The exception is stmt.ranged/p2718-exits-constexpr.cpp, where main's code from the image is the wrong one (WP-5951). `T` there has `constexpr ~T() { l->add(-id); }`, which has no exception specification and is therefore `noexcept` ([except.spec]). The importer `module w; int d() { Log l; loop(l, 1); return exits() + l.n; } int main() { return d(); }`, `-std=c++23 -w`, levels 22 and 19 alike:

    | | calls of `~T` in the importer | exit code |
    | main, from the image | 2 `invoke` with a landing pad, 1 `call` | 5 |
    | main, replayed (`-fno-kiln-bmi-image`) | 3 `call` | 5 |
    | this branch (replayed, it has no image) | 3 `call` | 5 |
    | clang 22 and 19, the plain text | 3 `call` | 5 |

(For clang the file's own `static_assert(exits())` is left out: the file marks it as a known failure of clang's constant evaluator.) The seven importers that can be run return 0 with all three compilers. The 16 refused modules of the test are imported and run too.

## Goldens and keys
- `xtask test tests/conformance/written_refs` at 22 and at 19 (`KILN_ORACLE=19`): 685 of 685. `--bmi-kind 1`: 51 and 1 skipped, `--bmi-kind 2`: 52.
- Keys sweep (level 22, libc++ 19 headers, g++ 16.1): 676 pass, 9 skipped for their compiler version; ceilings: 6 changed tests, 0 problems. This host is x86_64: the aarch64 lanes are not covered.
- `kiln_entry_cost`: 13 pass, no digest changed.

## Evaluator cost
`bench/oven`, 29 programs with their own arguments, user instructions and peak memory, least of 5 runs, against the WP-5584 base: +0.20 % string-view-pairs, +0.12 % churn-mixed, all others at most +0.01 %; memory +0 to +1 MiB. (Counts are valid at any load.)

## How it was measured
The grids of the tests compile one program per compiler run. One grid of the probes held eleven automatic variables in one unit; repeated with one form per unit (11 forms, levels 22 and 19; text, precompiled header, module file, declaration image): the four agree in all 22 rows.
The test for limits (`a_file_written_under_other_limits`) fails on the earlier build that had the verdicts but not the limits in the file: written with the low limit and read with the default, the module file left `u_bound` with 7 elements (the writer's) beside `u_count` with 6.

## Not run by us
- The external C++ library.
