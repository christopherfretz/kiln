# WP-5712 step 1: when one evaluation of a shared static initializer may serve every instantiation

State: report before code. No product code was written. Base: WP-5584's head cff51e4ad. "main" is 301d44dbb. Both are release builds on x86_64 Linux.
Statements marked (reading) come from the code only; everything else was run.

## 0. Answers in short

1. **The list** (section 1): 14 items. For nine (1, 2, 4-10) a program gives two instantiations different answers in at least one compiler; for item 4 that is g++ only. For five (3, 11-14) I found no such program, and they are listed from the code (reading). kiln gives the same answer at levels 22 and 19 in all 96 programs, and clang++-22 and clang++-19 agree in all of them.
2. **"Share once constant" and "share once failed" are both wrong.** A constant answer can change to another constant (`__builtin_constant_p`: 2, then 1), and can become *not* constant (weak attribute: 5, then dynamic).
3. **One item is not about the point at all but about WHICH variable is initialized**: `N(&X<int>::m)` with a constructor that compares its argument with `this` gives 5 for `X<int>` and 6 for `X<long>`, in either order. The package text does not name it. Main gets it wrong today (6 6, or 5 5 with the order swapped); the base is right.
4. **(a)**: the second evaluation can be skipped, not reused, when the first one failed at a read that no fold can make either, and met nothing that depends on the evaluation mode. This gives 1 evaluation instead of 2.
5. **What the time is spent on is (a), not (b).** On the bench row the first evaluation of instantiations 2..500 is a hit in the call memo (499 hits); the second one, the fold, never enters the memo and runs 500 times. The constant case costs only 3 % over main at 500 instantiations.
6. **Two regressions of the base against main were found on the way** (section 5): `X<long>::m` starts as 0 where clang, g++ and main give 5.

## 1. The list

### 1.1 How the programs work

Every row uses this program; the table columns fill the three gaps:

```cpp
extern "C" int printf(const char *, ...);
BEFORE
template <class T> struct X { static TYPE m; };
template <class T> TYPE X<T>::m = INITIALIZER;
template TYPE X<int>::m;
BETWEEN
template TYPE X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

A result `0 5 / 5 5` reads: before dynamic initialization `X<int>::m` is 0 and `X<long>::m` is 5; in `main` both are 5. So the first is initialized dynamically and the second statically. Flags: `-std=c++20 -w`; the reflection programs and `n02_unwind`: `-std=c++26 -freflection`, with `--gcc-toolchain=<g++ 16.1>` for kiln. kiln was run with `-fclang-compat=22` and `-fclang-compat=19`.

### 1.2 The items

File:line are in `crates/kiln_oven/src` at the base. "Hook" says what the evaluator has there today.

| # | what the evaluation meets | where | programs | hook today |
|---|---|---|---|---|
| 1 | a function that is declared, not yet defined: function, constructor, destructor, virtual function, virtual destructor, `= default` outside the class, function template, member of a class template, friend defined by an instantiation | compile.rs:1194-1200 (`FState::Undefined`), vm.rs:3091-3097 (`Fault::Callee`), vm/exc.rs:487 | d01-d10, d12, c03 | state retried on each call; the failure itself is not marked |
| 2 | a variable without an initializer yet: `extern const`, reference, `const` class object, static data member, member of a class template, variable template | value.rs:2066-2110 (`mark_provisional`), 145-160 (`may_become_constant`) | v01-v03, v06-v08, v10 | `provisional`, `has_provisional_const` |
| 3 | a variable whose own evaluation is running or was given no verdict | value.rs:2434 and 2527 (`Evaluating`), 2541 (`NotEvaluated`) | v04, v05, v09, i12, i13: no difference seen, because the base settles a variable at its declaration | `mark_provisional` |
| 4 | an array of unknown bound | value.rs:158-161, vm/builtins.rs:791 | a01; a02-a05 are a known gap (section 5) | as item 2 |
| 5 | an incomplete class: object size, alignment, member pointer | ty.rs:1136-1150 (`provisional_slot`), memptr.rs:172-195 (`pending`), vm/builtins.rs:791 | c01, c02, w05 | none in the answer; slots rebuilt by `refresh` |
| 6 | a trial that swallows a failure and goes on with another value: `__builtin_constant_p`, `__builtin_object_size`, a contract predicate | vm.rs:1190-1225, 2786-2805 | p01, p02, p03, p05, m03 | `no_memo`, for some causes only |
| 7 | a weak attribute on a later declaration: a constant turns into a non-constant | vm.rs:2546, 2555, 4053 (`is_weak`) | w01, w02, m01, p06 | none |
| 8 | an `alloc_size` attribute on a later declaration | compile/builtins.rs:699 (`redecls_of`); PURE and CONST are read the same way at 189-202 (no program) | w06 | none |
| 9 | a reflection query | vm/meta.rs:189 (`PointDependent`), lib.rs:1341 (`mark_impure`) | r01, r02, r03 | `impure` |
| 10 | the variable itself: its address compared, stored in its value, or its members read during initialization | value.rs:269-285 (`run.object`, `place_init_object`), 305-330 (`bind_object`), vm.rs:4933, vm/builtins.rs:262 | i01, i09, i10 | none for the comparison |
| 11 | a temporary whose lifetime the variable extends: one object per variable | value.rs:792, 2211, 842 | i02 (no wrong answer possible today: main gives distinct objects) | none |
| 12 | (reading) a resource limit: steps, depth, memory, native stack, nesting of initializers | failure.rs:55-59, value.rs:2141-2160 | z01: no difference | `impure` at the nesting limit; the base keeps no verdict |
| 13 | (reading) level 19 only: values that relied on a behaviour level 22 rejects; the check starts when the unit records the first one | lib.rs:2159, ast.rs `has_eval_rejected` | none found (e01: no difference) | `last_rejected` |
| 14 | (reading) the alignment of a declaration | vm/builtins.rs:705, 743, compile.rs:5078 | w03, w04, m02: no difference, kiln and clang ask the declaration that was named; w05 differs through the class (item 5) | none |

Results of the programs that differ between the two instantiations or guard a fix:

| program | clang 22 = 19 | g++ 16.1 | main 301d44dbb | base cff51e4ad |
|---|---|---|---|---|
| d01_func | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d02_ctor | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d03_ctor_default | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d04_dtor | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d05_virtual | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d06_virtual_dtor | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d07_template | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d08_member_template_class | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d09_friend | 0 0 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d10_nested_call | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d12_cmp_default | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| c03_undefined_uses_class | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v01_extern_const | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v02_extern_const_double | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v03_member | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 0 / 5 5 |
| v06_reference | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v07_const_struct | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v08_static_member | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v10_var_template | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 0 / 5 5 |
| a01_array_read | 0 0 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| c01_object_size | 0 16 / 16 16 | 0 0 / 16 16 | 16 16 / 16 16 | 0 16 / 16 16 |
| c02_member_pointer | 0 6 / 6 6 | 0 6 / 6 6 | 6 6 / 6 6 | 0 6 / 6 6 |
| w05_aligned_class | 0 5 / 5 5 | rejected | 5 5 / 5 5 | 0 5 / 5 5 |
| p01_constant_p_func | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p02_constant_p_var | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p03_constant_p_nested | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p05_choose | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p06_constant_p_weak | 1 2 / 1 2 | 2 1 / 2 1 | 2 2 / 2 2 | 1 2 / 1 2 |
| m03_memo_nested_static_local | 2 1 / 2 1 | 1 1 / 1 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| w01_weak | 5 0 / 5 5 | rejected | 0 0 / 5 5 | 5 0 / 5 5 |
| w02_weak_function | 5 0 / 5 5 | rejected | 0 0 / 5 5 | 5 0 / 5 5 |
| m01_memo_weak | 5 0 / 5 5 | rejected | 0 0 / 5 5 | 5 0 / 5 5 |
| w06_alloc_size | -1 -1 / -1 -1 | -1 -1 / -1 -1 | 16 16 / 16 16 | -1 16 / -1 16 |
| r01_reflect_members | rejected | 1 2 / 1 2 | 1 2 / 1 2 | 1 2 / 1 2 |
| r02_reflect_complete | rejected | 6 5 / 6 5 | 6 5 / 6 5 | 6 5 / 6 5 |
| i01_self | 1 1 / 1 1 | 1 1 / 1 1 | 0 1 / 0 1 | 1 1 / 1 1 |
| i09_address_compare | 5 6 / 5 6 | 5 6 / 5 6 | 6 6 / 6 6 | 5 6 / 5 6 |
| i10_address_compare_swapped | 5 6 / 5 6 | 5 6 / 5 6 | 5 5 / 5 5 | 5 6 / 5 6 |
| k01_constant_evaluated | 0 30 / 55 30 | 0 30 / 55 30 | 30 30 / 30 30 | 0 30 / 55 30 |


"rejected" for clang on the `r` programs: clang has no reflection. For g++ on the `w`/`m01` programs: g++ refuses a weak attribute after a use, and has no `__builtin_is_aligned`.

Checked and found stable (programs in the appendix): a use of a function that is already defined, `source_location::current()` and `__PRETTY_FUNCTION__` per instantiation (each instantiation prints its own function name), rounding pragmas, `noexcept`, an enumeration defined later, a type that depends on the argument, `S::S() = default` of a constructor that is not `constexpr`. `constexpr` added by a later declaration is an error in every compiler (u06).

### 1.3 Why the list is complete

`kiln_oven` does not depend on `kiln_sema`. An evaluation can learn something from outside only through four channels, and each was enumerated:

- **A. Calls into sema.** All go through the trait `SemaBridge` (lib.rs:419-763). Its methods were read with their implementation in `oven_bridge.rs:277-620`. Those whose answer can change during the unit: `ensure_body` (item 1), `ensure_layout`, `opaque_size_align`, `member_layout`, `subobjects`, `final_overrider` (item 5: fixed once the class is complete), `decl_align`, `alignof_decl` (item 14), `is_nothrow` (resolved once, then kept), the `meta*` methods (item 9), `set_temporary_value` (item 11). The rest are constants of the unit, write to the constant store or the diagnostics, or belong to evaluation sessions and host calls, which an ordinary compile does not use.
- **B. Reads of the AST.** A script lists every accessor the crate calls: 215 names at 1885 places. 145 of them, at 1357 places, read expression, statement, type, list, string and constant nodes, which are fixed once the initializer is complete. The other 70, at 528 places, read declarations and side tables. A second script, which looks for any public AST method called through an alias, added nothing that grows later except the value stored for an immediate invocation in a default argument (compile.rs:9003-9005). Of the declaration reads, those that can change are: `definition`, `latest`, `decls.function` body (item 1); `decls.var`, `redecls_of` in `var_info` (items 2-4); `definition`/`COMPLETE`/`completed_records` of a class (item 5); `is_weak` (7); `attrs` over `redecls_of` (8); `has_eval_rejected`, `var_eval_rejected`, `expr_eval_rejected` (13).
- **C. State the evaluator keeps between evaluations** (`struct Oven`, lib.rs:830-1064): compiled functions, resolved globals, call memo, type slots, member pointers. A cached entry can hide that it once depended on the point. This matters: the flag described in section 4 must also keep such a call out of the memo, else a hit would look clean.
- **D. The parameters of the evaluation**: the variable (items 10, 11), its type, the mode (section 2) and the limits (12).

The check from the other side: the methods of the AST that write to an existing declaration were listed too, and each that the evaluator can observe maps to one of the items above.

**What this does not prove.** The scripts match method names in the source; the classification of the 70 names is my reading. So the design does not rely on the list alone: section 4 refuses to share after ANY failure it does not know to be safe. A forgotten item can then cost time only if it ends in a failure; one that ends in a value would still be wrong code. Items 6, 7, 8, 9 and 10 are the ones that end in a value, and are where a review should look hardest.

## 2. How the second evaluation of (a) can use the first

The first evaluation is strict and in a constant context. The second is clang's fold outside a constant context: `__builtin_is_constant_evaluated()` is false, a `const double` can be read, an address can be cast to an integer, NaN and infinity are kept, allocations may leak. The partial result of the first is not usable as such: a call it finished may give another value in the other mode.

These need the second evaluation; each is initialized statically by clang and by kiln, and must stay so:

| program | clang 22 = 19 | g++ 16.1 | main 301d44dbb | base cff51e4ad |
|---|---|---|---|---|
| m1_constant_evaluated | 9 / 9 | 9 / 9 | 9 / 9 | 9 / 9 |
| m2_const_double | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| m3_address_cast | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| m4_float | 1 / 1 | 0 / 1 | 1 / 1 | 1 / 1 |
| m5_enum | 9 / 9 | 9 / 9 | 9 / 9 | 9 / 9 |
| m7_leak | 1 / 1 | 0 / 1 | 1 / 1 | 1 / 1 |
| m8_refold_const | 9 / 9 | 0 / 9 | 9 / 9 | 9 / 9 |
| ma_nested_call | rejected | 9 / 9 | 9 / 9 | 9 / 9 |
| k02_constant_evaluated_rt | 9 9 / 9 9 | 9 9 / 9 9 | 9 9 / 9 9 | 9 9 / 9 9 |


**Proposal: a verdict from the first run.** Skip the second evaluation, and settle the variable as dynamic, when both hold:

- the first failed at a read of a variable that is neither `const` nor `constexpr` nor a reference, nor an array of unknown bound (`rt` in the bench), or at a call of a function that is not `constexpr`; a fold fails there too;
- it met nothing whose result depends on the mode before that. Places (reading): vm.rs:889 (a `const` local), 1255 (contract), 2724-2754 (constant context asked or changed), 2795 (`__builtin_constant_p`), 2810 (fold state), value.rs:2036 and 2049 (`fold_outer`), and a memo hit of a call that met one of these, which needs one bit in the memo entry.

Any other failure runs the fold as today. Effect (predicted, not measured): `work(N) + rt` takes 1 evaluation instead of 2, in an emitting run and in a syntax-only one. It is better than main, which takes 2 when emitting.

Two alternatives:

- *Let the fold read the memo entries of the strict run.* Saves the time but not the count: a memo hit is charged the steps of the call. It would help where the fold is really needed. Needs the same mode bit. Not proposed for the first version.
- *Keep the value of a successful fold.* A variable whose fold succeeds is folded once by sema and once more per variable by code generation. All variables of one initializer are folded there at the same point, the end of the unit, so one fold per initializer is enough. About 10 lines, no new condition. Proposed.

An initializer list costs one more evaluation per element that code generation stores by itself. That needs the element's value, so it stays.

## 3. Counters

Method: steps of `-fconstexpr-stats` (`steps` + `trials`), which charge a memo hit in full.

**The bench row** `bench/frontend/static-init-instantiations.cpp` (500 instantiations of `work(2000) + rt`), `-std=c++26 -w`. "Emit" is `-S -emit-llvm -o /dev/null`. Counters are the same at levels 22 and 19; instructions are user instructions, median of 5, at 22 (19 differs by less than 1.3 %).

| | main emit | base emit | main syntax only | base syntax only |
|---|---|---|---|---|
| trials (failed) | 3 (2) | 1001 (1000) | 0 | 1000 (1000) |
| steps | 4 010 | 2 005 000 | 0 | 2 005 000 |
| memo hits / misses | 0 / 2 | 499 / 501 | 0 / 0 | 499 / 501 |
| static bytes | 8 | 4 000 | 0 | 4 000 |
| instructions | 167.0 M | 1 143.8 M | 70.0 M | 1 050.6 M |
| peak RSS, KB | 31 232 | 31 232 | 25 344 | 25 856 |

The 501 misses are one strict evaluation and 500 folds. The comment in the bench file ("1000 evaluations") is right for the charged steps; about half of them are not executed.

**Evaluations of the call for 1 / 5 / 20 / 500 instantiations.** Static data member; a variable template gives the same numbers, a static local differs where noted. Levels 22 and 19 are equal.

| initializer | main emit | base emit | main syntax only | base syntax only |
|---|---|---|---|---|
| `work(1000) + rt` | 2 / 2 / 2 / 2 | 2 / 10 / 40 / 1000 | 0 | 2 / 10 / 40 / 1000 (local: 1 / 5 / 20 / 500) |
| `work(1000)` | 1 / 1 / 1 / 1 | 1 / 5 / 20 / 500 | 0 | 1 / 5 / 20 / 500 |
| `__builtin_is_constant_evaluated() ? rt : work(1000)` | 2 / 2 / 2 / 2 | 3 / 11 / 41 / 1001 (local: 2 / 6 / 21 / 501) | 0 | 1 / 5 / 20 / 500 (local: 0) |
| `A{work(1000), rt}` | 6 / 18 / 63 / 1503 | 6 / 18 / 63 / 1503 | 2 / 6 / 21 / 501 | 4 / 16 / 61 / 1501 (local: 3 / 11 / 41 / 1001) |

- The third row is the worst for time: nothing in it is a memo hit. At 500: main 234.5 M instructions, base 1 273.2 M.
- The second row costs little: 211.3 M against 218.1 M.
- **The last row grows with the instantiations on main too.** The list is built again for each instantiation (inferred from main's counts), so there is no shared initializer to key on. Its programs also count checks outside this package. "Back to a constant number" cannot be reached for lists by this design.

## 4. Design

**Evaluator (`kiln_oven`).** One counter `point_reads` beside `impure`. It goes up at each place where an answer can depend on the point or on the variable: items 2-11, 13 and 14, and wherever `impure` or `no_memo` goes up today. A call during which it changed is not put in the memo. A second flag records mode-dependent results (section 2). At the end `static_init` also returns `shareable`: the counter did not change, and the evaluation either succeeded or failed at one of the two safe failures of section 2. **Every other failure is not shareable**; that covers items 1 and 12 without a hook of their own.

**Sema (`static_init_facts.rs`).** A map from the initializer to the kept answer, with the variable's type including `const`, and whether it is folded again. An entry is made only if the variable was instantiated from a pattern that holds the same initializer, so its size is bounded by the number of such patterns. On a hit the answer is recorded as if evaluated. The map lives for the unit and is not written to a PCH or a module, so I expect no format change.

**Not shared at all:** when declaration extents are recorded or a session is replayed (each evaluation records what it asked, per declaration), and at level 19 once the unit has a rejected value. The destruction check stays per variable.

**Code generation (`fold.rs`).** One fallback fold per initializer (section 2).

**Size (estimate):** evaluator 110-140 lines, sema 60-80, code generation 10-20; tests about 300. This is above the 150 lines estimated before, because of items 7, 8 and 10 and the mode flag.

**Expected counts (predicted):** `work(N) + rt` 1, `work(N)` 1, the third row 3, each for any number of instantiations; lists as on main in an emitting run.

### Risks

1. A place that ends in a value and is not hooked (section 1.3). Mitigation: the tests below, and a debug check that evaluates again on every hit and compares; I propose it for debug builds, run over the whole corpus.
2. Keeping calls out of the memo that are in it today (weak, `alloc_size`). Rare; the constexpr bench will show it.
3. A hook on a hot path. The pointer comparison (item 10) and the memo entry are the only ones; both must be measured.
4. Lost diagnostics: only silent evaluations are skipped (reading); the overflow warning, `-Wconstant-evaluated` and the contract check run their own evaluations. To be checked with the corpus.

### Mutant and test per item

Each test is the program's start values, at levels 22 and 19, plus the count for the shareable cases.

| item | mutant | killed by |
|---|---|---|
| 1 | count an undefined function as a safe failure | d01, d02, d04, d06, d07, d09 |
| 2 | no hook for a variable without initializer, and its read counts as safe | v01, v02, v06, v07 |
| 3 | no hook for `Evaluating` | none found: to be written, or the mutant shown equivalent |
| 4 | an array of unknown bound counts as an ordinary variable | none today: a01 is static from the start in kiln (section 5) |
| 5 | an incomplete class counts as safe | c01, c02, w05 |
| 6 | no hook in the trial | p01, p02, p03, p05 |
| 7 | no hook at `is_weak` | w01, w02, p06; through the memo: m01 |
| 8 | no hook at `alloc_size` | w06 |
| 9 | no hook for reflection | r01 and r02 only if their initializer is shared; r03 does not kill it. To be settled with the first build |
| 10 | no hook at the comparison; no hook at the stored address | i09 and i10; i01 |
| 11 | no hook at the extended temporary | i02 only if its initializer is shared, as item 9 |
| 12 | a limit counts as safe | a count test with a low `-fconstexpr-steps`, to be written |
| 13 | shared at level 19 with a rejected value | no program found |
| 14 | no hook at the alignment | no program found; the hook is then only a precaution |
| (a) | skip the fold after any failure; ignore the mode flag | m2, m3, m4, m5; m8 |
| all | share always | every row above that differs |

The three programs named in the package are v01, p01 and k01 (k01 as a static data member instead of a static local).

## 5. Found on the way

1. **Base wrong for the second instantiation, where main is right:** `v03_member` and `v10_var_template`. (Main is wrong for the first one: `X<int>::m` is 5 before start-up instead of 0. The base repairs that and loses the other.) The definition of a member of a class template, or of a variable template, comes between the two instantiations. clang and g++: `0 5`. main: `5 5`. Base: `0 0`, so `X<long>::m` is 0 at start-up instead of 5. Cause (reading, not confirmed): the evaluation is speculative and nothing instantiates the variable's definition at that point. This belongs to WP-5584, not here. Sharing does not change it.
2. `x03_immediate`: an immediate call in the shared initializer is evaluated once, at the template: kiln `2 2`, clang and g++ `2 1`. Main is the same. Also `r03`: kiln `6 6`, g++ `6 5`.
3. `w06_alloc_size`: clang and g++ use the attribute only on the declaration that was named: `-1 -1`. Base `-1 16`, main `16 16`.
4. `a01_array_read`: kiln `5 5` (main and base), clang `0 0`, g++ `0 5`. `a02`, `a03`, `a05`: kiln initializes pointer arithmetic on an array of unknown bound dynamically, clang and g++ statically. Main is the same.
5. `md_overflow`, `mc_reinterpret`: kiln initializes dynamically, clang and g++ statically. Main is the same.

## 6. Not proved, not run

- No prototype: every count and size in sections 2 and 4 is a prediction.
- No program in which two instantiations differ for items 3, 11, 12, 13 and 14. The PURE and CONST attributes on a later declaration (item 8) were not tried.
- Whether the initializers of i02, i03, r01 and r02 are shared nodes is not known; main's right answers suggest they are not.
- Only x86_64. Not run: the corpus, the all-headers units, the constexpr bench.
- The two safe failures of section 2 are safe by reading.

## 7. Rulings needed

1. **Initializer lists**: they grow with the instantiations on main too. Leave them out (proposed), or make them a part of this package?
2. **Class types** (`static S s;` with a constructor call): share them, with the hooks of item 10 (proposed), or only scalars, which makes item 10 disappear but leaves constructor calls evaluated once per instantiation?
3. **The debug check that evaluates again on every hit**: wanted in the product code (proposed), or only as a throwaway for the validation?
4. **Finding 5.1**: does WP-5584 take it, before it lands?

## Appendix A: the programs that use the common frame

| program | before | initializer (type) | between the two instantiations |
|---|---|---|---|
| a01_array_read | `extern const int a[];` | `a[1]` (`int`) | `const int a[] = {4, 5};` |
| a02_array_address | `extern int a[];` | `&a[5]` (`int *`) | `int a[2];` |
| a03_array_diff | `extern int a[]; constexpr int d(int *p) { return int(&p[2] - &p[0]) + 3; }` | `d(a)` (`int`) | `int a[2];` |
| a04_object_size | `extern int a[];` | `(int)__builtin_object_size(a, 0)` (`int`) | `int a[4];` |
| a05_diff_direct | `extern int a[];` | `int(&a[2] - &a[0]) + 3` (`int`) | `int a[2];` |
| c01_object_size | `struct C; extern C c;` | `(int)__builtin_object_size(&c, 0)` (`int`) | `struct C { int x[4]; }; C c;` |
| c02_member_pointer | `struct C; extern int C::*const mp;` | `mp == nullptr ? 5 : 6` (`int`) | `struct C { int x; }; constexpr int C::*const mp = &C::x;` |
| c03_undefined_uses_class | `struct C; constexpr int late(const C *); extern const C c;` | `late(&c)` (`int`) | `struct C { int x; }; constexpr C c = {5}; constexpr int late(const C *p) { return p->x; }` |
| d01_func | `constexpr int late(int);` | `late(1)` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| d02_ctor | `struct S { int x; constexpr S(int); };` | `S(5).x` (`int`) | `constexpr S::S(int v) : x(v) {}` |
| d03_ctor_default | `struct S { int x = 5; constexpr S(); };` | `S().x` (`int`) | `constexpr S::S() = default;` |
| d04_dtor | `struct S { int x; constexpr S() : x(5) {} constexpr ~S(); };` | `S().x` (`int`) | `constexpr S::~S() {}` |
| d05_virtual | `struct B { constexpr virtual int f() const { return 1; } }; struct D : B { constexpr int f() const override; }; constexpr int call(const B &b) { return b.f(); }` | `call(D())` (`int`) | `constexpr int D::f() const { return 5; }` |
| d06_virtual_dtor | `struct B { constexpr virtual ~B(); }; constexpr int del() { delete new B; return 5; }` | `del()` (`int`) | `constexpr B::~B() {}` |
| d07_template | `template <class T> constexpr T g(T);` | `g(1)` (`int`) | `template <class T> constexpr T g(T x) { return x + 4; }` |
| d08_member_template_class | `template <class T> struct M { static constexpr int g(int); };` | `M<int>::g(1)` (`int`) | `template <class T> constexpr int M<T>::g(int x) { return x + 4; }` |
| d09_friend | `template <class T> struct F { friend constexpr int fr(int x) { return x + 4; } }; constexpr int fr(int);` | `fr(1)` (`int`) | `template struct F<int>;` |
| d10_nested_call | `constexpr int late(int); constexpr int h(int x) { return late(x); }` | `h(1)` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| d11_generic_defined | `template <class T> constexpr T g(T x) { return x + 4; }` | `g(1)` (`int`) | `int unrelated;` |
| d12_cmp_default | `struct S { int x; constexpr bool operator==(const S &) const; };` | `S{1} == S{1} ? 5 : 6` (`int`) | `constexpr bool S::operator==(const S &) const = default;` |
| d13_call_before_read | `constexpr int late(int); extern int rt;` | `rt + late(1)` (`int`) | `constexpr int late(int x) { return x + 4; } int rt = 0;` |
| d14_read_before_call | `constexpr int late(int); extern int rt;` | `late(1) + rt` (`int`) | `constexpr int late(int x) { return x + 4; } int rt = 0;` |
| f01_fenv_round | (none) | `1.0 / 3.0` (`double`) | `#pragma STDC FENV_ROUND FE_UPWARD` |
| i01_self | `struct S { const S *p; int x; constexpr S() : p(this), x(5) {} };` | `S()` (`S`) | `int unrelated;` |
| i02_temporary | (none) | `5` (`const int &`) | `int unrelated;` |
| i03_init_list | `#include <initializer_list>` | `{1, 2}` (`std::initializer_list<int>`) | `int unrelated;` |
| k01_constant_evaluated | `constexpr int f(int);` | `f(0)` (`int`) | `constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }` |
| k02_constant_evaluated_rt | `extern int rt;` | `__builtin_is_constant_evaluated() ? rt : 9` (`int`) | `int unrelated;` |
| p01_constant_p_func | `constexpr int late(int);` | `__builtin_constant_p(late(1)) ? 1 : 2` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| p02_constant_p_var | `extern const int n;` | `__builtin_constant_p(n) ? 1 : 2` (`int`) | `const int n = 5;` |
| p03_constant_p_nested | `constexpr int late(int); constexpr int h(int x) { return __builtin_constant_p(late(x)) ? 1 : 2; }` | `h(1)` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| p04_constant_p_in_const | `constexpr int late(int); constexpr int h(int x) { return __builtin_constant_p(late(x)) ? 1 : 2; } const int c = h(1);` | `c` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| p05_choose | `constexpr int late(int);` | `__builtin_constant_p(late(1)) && late(1) == 5 ? 1 : 2` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| p06_constant_p_weak | `extern int w;` | `__builtin_constant_p(&w != nullptr) ? 1 : 2` (`int`) | `extern int w __attribute__((weak)); int w;` |
| s01_plain | `extern int rt;` | `rt` (`int`) | `int unrelated;` |
| s02_noexcept | `template <class T> struct N { constexpr int f() noexcept(sizeof(T) > 0) { return 5; } };` | `N<int>().f()` (`int`) | `int unrelated;` |
| s03_enum | `enum E : int; constexpr int up(E e) { return int(e) + 4; }` | `up(E(1))` (`int`) | `enum E : int { one = 1 };` |
| u06_redeclared_constexpr | `int f(int);` | `f(1)` (`int`) | `constexpr int f(int x) { return x + 4; }` |
| u07_default_not_constexpr | `struct S { int x = 5; S(); };` | `S().x` (`int`) | `S::S() = default;` |
| v01_extern_const | `extern const int n;` | `n` (`int`) | `const int n = 5;` |
| v02_extern_const_double | `extern const double n;` | `n` (`double`) | `const double n = 5;` |
| v03_member | `template <class T> struct V { static const int n; };` | `V<int>::n` (`int`) | `template <class T> const int V<T>::n = 5;` |
| v04_through_const | `constexpr int late(int); const int a = late(1);` | `a` (`int`) | `constexpr int late(int x) { return x + 4; }` |
| v05_through_const_double | `constexpr int late(int); const double a = late(1);` | `a` (`double`) | `constexpr int late(int x) { return x + 4; }` |
| v06_reference | `extern const int &r; const int five = 5;` | `r` (`int`) | `const int &r = five;` |
| v07_const_struct | `struct P { int a, b; }; extern const P p;` | `p.b` (`int`) | `constexpr P p = {1, 5};` |
| v08_static_member | `struct S { static const int n; };` | `S::n` (`int`) | `const int S::n = 5;` |
| v09_becomes_dynamic | `extern const int n;` | `n` (`int`) | `extern int rt; const int n = rt; int rt = 5;` |
| v10_var_template | `template <class T> extern const int tv;` | `tv<int>` (`int`) | `template <class T> const int tv = 5;` |
| v11_var_template_defined | `template <class T> const int tv = 5;` | `tv<int>` (`int`) | `int unrelated;` |
| v12_member_defined | `template <class T> struct V { static const int n; }; template <class T> const int V<T>::n = 5;` | `V<int>::n` (`int`) | `int unrelated;` |
| w01_weak | `extern int w;` | `&w != nullptr ? 5 : 6` (`int`) | `extern int w __attribute__((weak)); int w;` |
| w02_weak_function | `int wf();` | `&wf != nullptr ? 5 : 6` (`int`) | `int wf() __attribute__((weak)); int wf() { return 0; }` |
| w03_aligned | `extern int w;` | `__builtin_is_aligned(&w, 64) ? 5 : 6` (`int`) | `extern int w __attribute__((aligned(64))); int w;` |
| w04_alignof | `extern int w;` | `(int)__alignof__(w)` (`int`) | `extern int w __attribute__((aligned(64))); int w;` |
| x03_immediate | `constexpr int late(int); consteval int ce() { return __builtin_constant_p(late(1)) ? 1 : 2; }` | `ce()` (`int`) | `constexpr int late(int x) { return x + 4; }` |


For `double` the program prints `(int)(X<int>::m * 3 > 1)` and `X<int>::m == X<long>::m` in f01 and the value cast to `int` elsewhere; i01 prints whether `m.p` is the address of its own variable; i02 whether the two references are bound and distinct; i03 the size and whether the two arrays are distinct; a02 whether the pointers are not null. s01 and k02 define `int rt = 7;` at the end.

## Appendix B: the other programs

**i09_address_compare**

```cpp
extern "C" int printf(const char *, ...);
struct N; extern N *const seen;
struct N { int x; constexpr N(const N *p) : x(p == this ? 5 : 6) {} };
template <class T> struct X { static N m; };
template <class T> N X<T>::m = N(&X<int>::m);
template N X<int>::m;
template N X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m.x, X<long>::m.x); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**i10_address_compare_swapped**

```cpp
extern "C" int printf(const char *, ...);
struct N { int x; constexpr N(const N *p) : x(p == this ? 5 : 6) {} };
template <class T> struct X { static N m; };
template <class T> N X<T>::m = N(&X<int>::m);
template N X<long>::m;
template N X<int>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m.x, X<long>::m.x); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**m01_memo_weak**

```cpp
extern "C" int printf(const char *, ...);
extern int w;
constexpr int nn(int *p) { return p != nullptr ? 5 : 6; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = nn(&w);
template int X<int>::m;
extern int w __attribute__((weak));
int w;
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**m03_memo_nested_static_local**

```cpp
extern "C" int printf(const char *, ...);
constexpr int late(int);
constexpr int h(int x) { return __builtin_constant_p(late(x)) ? 1 : 2; }
template <class T> int loc() { static int v = h(1); return v; }
template int loc<int>();
constexpr int late(int x) { return x + 4; }
template int loc<long>();
void show(const char *when) { printf("%s %d %d ", when, loc<int>(), loc<long>()); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**w05_aligned_class**

```cpp
extern "C" int printf(const char *, ...);
struct C;
extern C c;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = __builtin_is_aligned(&c, 4) ? 5 : 6;
template int X<int>::m;
struct alignas(8) C { int x; };
C c;
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**w06_alloc_size**

```cpp
extern "C" int printf(const char *, ...);
void *my(int);
template <class T> struct X { static int m; };
template <class T> int X<T>::m = (int)__builtin_object_size(my(16), 0);
template int X<int>::m;
void *my(int) __attribute__((alloc_size(1)));
template int X<long>::m;
void *my(int) { return nullptr; }
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**r01_reflect_members**

```cpp
#include <meta>
extern "C" int printf(const char *, ...);
namespace ns { int a; }
consteval int count() { return (int)members_of(^^ns, std::meta::access_context::unchecked()).size(); }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = count();
template int X<int>::m;
namespace ns { int b; }
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**r02_reflect_complete**

```cpp
#include <meta>
extern "C" int printf(const char *, ...);
struct C;
constexpr int q() { if (std::is_constant_evaluated()) { return 1; } return 2; }
consteval int comp() { return is_complete_type(^^C) ? 5 : 6; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = comp();
template int X<int>::m;
struct C {};
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**r03_reflect_constexpr_caller**

```cpp
#include <meta>
extern "C" int printf(const char *, ...);
struct C;
constexpr auto cr = ^^C;
template <std::meta::info R> constexpr int comp() { constexpr bool b = is_complete_type(R); return b ? 5 : 6; }
consteval int late(int);
constexpr int esc(int x) { return is_complete_type(^^C) ? x : 6; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = esc(5);
template int X<int>::m;
struct C {};
template int X<long>::m;
void show(const char *when) { printf("%s %d %d ", when, X<int>::m, X<long>::m); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**l01_srcloc_function**

```cpp
#include <source_location>
extern "C" int printf(const char *, ...);
template <class T> const char *loc() { static const char *v = std::source_location::current().function_name(); return v; }
template const char *loc<int>();
template const char *loc<long>();
void show(const char *when) { printf("%s '%s' '%s' ", when, loc<int>(), loc<long>()); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**m8_refold_const**

```cpp
extern "C" int printf(const char *, ...);
extern int rt;
const int cx = __builtin_is_constant_evaluated() ? rt : 9;
int v = cx;
int rt = 7;
void show(const char *when) { printf("%s %d ", when, (int)v); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```

**ma_nested_call**

```cpp
extern "C" int printf(const char *, ...);
extern int rt;
constexpr int h(int x) { return __builtin_is_constant_evaluated() ? rt : x; }
int v = h(9);
int rt = 7;
void show(const char *when) { printf("%s %d ", when, (int)v); }
struct Early { Early() { show("start"); } };
__attribute__((init_priority(101))) Early early;
int main() { show("main"); }
```



m1-mc: one variable, no template: m1 `int v = __builtin_is_constant_evaluated() ? rt : 9;`, m2 `const double d = 2.5; double v = d + 1;`, m3 `int g; long v = (long)&g;`, m4 `double v = {1.0 / 0.0};`, m5 `enum E { one = 1 }; E v = static_cast<E>(9);`, m7 `bool v = (bool)new int(4);`, md `constexpr int mx = 2147483647; int v = mx + 1;`, mc `int g; int *v = (int *)(long)&g;`.

## Appendix C: every result

| program | clang 22 = 19 | g++ 16.1 | main 301d44dbb | base cff51e4ad |
|---|---|---|---|---|
| a01_array_read | 0 0 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| a02_array_address | 1 1 / 1 1 | 1 1 / 1 1 | 0 0 / 1 1 | 0 0 / 1 1 |
| a03_array_diff | 5 5 / 5 5 | 5 5 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 |
| a04_object_size | 0 0 / 16 16 | 0 0 / 16 16 | 0 0 / 16 16 | 0 0 / 16 16 |
| a05_diff_direct | 5 5 / 5 5 | 5 5 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 |
| c01_object_size | 0 16 / 16 16 | 0 0 / 16 16 | 16 16 / 16 16 | 0 16 / 16 16 |
| c02_member_pointer | 0 6 / 6 6 | 0 6 / 6 6 | 6 6 / 6 6 | 0 6 / 6 6 |
| c03_undefined_uses_class | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d01_func | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d02_ctor | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d03_ctor_default | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d04_dtor | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d05_virtual | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d06_virtual_dtor | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d07_template | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d08_member_template_class | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d09_friend | 0 0 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d10_nested_call | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d11_generic_defined | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| d12_cmp_default | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| d13_call_before_read | 0 0 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 |
| d14_read_before_call | 0 0 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 |
| e01_enum_range | 9 9 / 9 9 | 9 9 / 9 9 | 9 9 / 9 9 | 9 9 / 9 9 |
| f01_fenv_round | 0 1 / 0 1 | 0 1 / 0 1 | 0 1 / 0 1 | 0 1 / 0 1 |
| i01_self | 1 1 / 1 1 | 1 1 / 1 1 | 0 1 / 0 1 | 1 1 / 1 1 |
| i02_temporary | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 |
| i03_init_list | 2 1 / 2 1 | 2 1 / 2 1 | 2 1 / 2 1 | 2 1 / 2 1 |
| i04_own_name | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 |
| i05_other_static | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| i06_lambda | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| i07_self_in_aggregate | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 |
| i08_self_dmi | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 |
| i09_address_compare | 5 6 / 5 6 | 5 6 / 5 6 | 6 6 / 6 6 | 5 6 / 5 6 |
| i10_address_compare_swapped | 5 6 / 5 6 | 5 6 / 5 6 | 5 5 / 5 5 | 5 6 / 5 6 |
| i12_own_value_in_shared | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| i13_own_member_value | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| i14_scalar_own_address | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 |
| k01_constant_evaluated | 0 30 / 55 30 | 0 30 / 55 30 | 30 30 / 30 30 | 0 30 / 55 30 |
| k02_constant_evaluated_rt | 9 9 / 9 9 | 9 9 / 9 9 | 9 9 / 9 9 | 9 9 / 9 9 |
| m01_memo_weak | 5 0 / 5 5 | rejected | 0 0 / 5 5 | 5 0 / 5 5 |
| m02_memo_aligned | 0 0 / 5 5 | rejected | 0 0 / 5 5 | 0 0 / 5 5 |
| m03_memo_nested_static_local | 2 1 / 2 1 | 1 1 / 1 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| m1_constant_evaluated | 9 / 9 | 9 / 9 | 9 / 9 | 9 / 9 |
| m2_const_double | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| m3_address_cast | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |
| m4_float | 1 / 1 | 0 / 1 | 1 / 1 | 1 / 1 |
| m5_enum | 9 / 9 | 9 / 9 | 9 / 9 | 9 / 9 |
| m6_constant_p | 2 / 2 | 2 / 2 | 2 / 2 | 2 / 2 |
| m7_leak | 1 / 1 | 0 / 1 | 1 / 1 | 1 / 1 |
| m8_refold_const | 9 / 9 | 0 / 9 | 9 / 9 | 9 / 9 |
| m9_const_struct_read | 5 / 5 | 5 / 5 | 5 / 5 | 5 / 5 |
| ma_nested_call | rejected | 9 / 9 | 9 / 9 | 9 / 9 |
| mb_plain | 0 / 8 | 0 / 8 | 0 / 8 | 0 / 8 |
| mc_reinterpret | 1 / 1 | 1 / 1 | 0 / 1 | 0 / 1 |
| md_overflow | -2147483648 / -2147483648 | -2147483648 / -2147483648 | 0 / -2147483648 | 0 / -2147483648 |
| n01_noexcept_later | 6 6 / 6 6 | 6 6 / 6 6 | 6 6 / 6 6 | 6 6 / 6 6 |
| n02_unwind | rejected | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| p01_constant_p_func | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p02_constant_p_var | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p03_constant_p_nested | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p04_constant_p_in_const | 2 2 / 2 2 | 2 2 / 2 2 | 2 2 / 2 2 | 2 2 / 2 2 |
| p05_choose | 2 1 / 2 1 | 2 1 / 2 1 | 1 1 / 1 1 | 2 1 / 2 1 |
| p06_constant_p_weak | 1 2 / 1 2 | 2 1 / 2 1 | 2 2 / 2 2 | 1 2 / 1 2 |
| r01_reflect_members | rejected | 1 2 / 1 2 | 1 2 / 1 2 | 1 2 / 1 2 |
| r02_reflect_complete | rejected | 6 5 / 6 5 | 6 5 / 6 5 | 6 5 / 6 5 |
| r03_reflect_constexpr_caller | rejected | 6 5 / 6 5 | 6 6 / 6 6 | 6 6 / 6 6 |
| s01_plain | 0 0 / 7 7 | 0 0 / 7 7 | 0 0 / 7 7 | 0 0 / 7 7 |
| s02_noexcept | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| s03_enum | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| t01_type_differs | 1000 232 / 1000 232 | 1000 232 / 1000 232 | 1000 232 / 1000 232 | 1000 232 / 1000 232 |
| t02_fold_modes | 1 1 / 1 1 | 0 0 / 1 1 | 1 1 / 1 1 | 1 1 / 1 1 |
| u06_redeclared_constexpr | rejected | rejected | rejected | rejected |
| u07_default_not_constexpr | 0 0 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 | 0 0 / 5 5 |
| v01_extern_const | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v02_extern_const_double | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v03_member | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 0 / 5 5 |
| v04_through_const | 0 0 / 0 0 | 0 0 / 5 5 | 5 5 / 5 5 | 0 0 / 0 0 |
| v05_through_const_double | 0 0 / 0 0 | 0 0 / 5 5 | 5 5 / 5 5 | 0 0 / 0 0 |
| v06_reference | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v07_const_struct | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v08_static_member | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 5 / 5 5 |
| v09_becomes_dynamic | 0 0 / 0 0 | 0 0 / 0 5 | 0 0 / 0 0 | 0 0 / 0 0 |
| v10_var_template | 0 5 / 5 5 | 0 5 / 5 5 | 5 5 / 5 5 | 0 0 / 5 5 |
| v11_var_template_defined | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| v12_member_defined | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 | 5 5 / 5 5 |
| w01_weak | 5 0 / 5 5 | rejected | 0 0 / 5 5 | 5 0 / 5 5 |
| w02_weak_function | 5 0 / 5 5 | rejected | 0 0 / 5 5 | 5 0 / 5 5 |
| w03_aligned | 0 0 / 5 5 | rejected | 0 0 / 5 5 | 0 0 / 5 5 |
| w04_alignof | 4 4 / 4 4 | 4 64 / 4 64 | 4 4 / 4 4 | 4 4 / 4 4 |
| w05_aligned_class | 0 5 / 5 5 | rejected | 5 5 / 5 5 | 0 5 / 5 5 |
| w06_alloc_size | -1 -1 / -1 -1 | -1 -1 / -1 -1 | 16 16 / 16 16 | -1 16 / -1 16 |
| x03_immediate | 2 1 / 2 1 | 2 1 / 2 1 | 2 2 / 2 2 | 2 2 / 2 2 |
| z01_step_limit | 1 / 1 | 1 / 1 | 1 / 1 | 1 / 1 |


l01, l02: every compiler prints the name of its own instantiation (`[T = int]`, `[T = long]`) at start-up and in `main`.
