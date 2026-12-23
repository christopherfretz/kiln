A defaulted secondary comparison was treated as deleted when its `==` or `<=>` was a non-member found by unqualified lookup, or, for a defaulted friend, a member. Valid code was rejected at compat levels 19 and 22.

After trying an operator function, overload resolution wrote its "rewritten" mark on the *last* candidate in the set. The function being defaulted is excluded and never added, so its mark landed on the candidate before it: the good `==` was relabelled "not rewritten", which deletes the function.

`add_candidate`, `add_template_candidate` and `add_reversed` now return the candidate they added, if any, and every caller marks it through that result.

This branch contains WP-5557 and lands after it.

## Changed answers

**Rejected, now accepted.**

```cpp
struct L { int m; bool operator!=(const L&) const; };
constexpr bool operator==(const L&, const L&) { return false; }
bool L::operator!=(const L&) const = default;   // was: would delete it after its first declaration
```

At level 19 the same happened when the operator is a function template, found through a using-directive or at global scope. Level 22 accepted these, because it adds templates after every other candidate:

```cpp
template<class T> constexpr bool operator==(const T&, const T&) { return true; }
struct L { int e; bool operator!=(const L&) const = default; };
int main() { return L{} != L{} ? 50 : 7; }   // 7, also for a local class, and for `<` through a `<=>` template
```

The defaulted `==` and `<=>` were hit too, depending on declaration order:

```cpp
struct M { int v; };
struct L;
bool operator==(const M&, M);
bool operator==(const L&, const L&);   // swapped with the line above, it was accepted
struct L { M m; friend bool operator==(const L&, const L&); };
bool operator==(const L&, const L&) = default;
```

**WRONG CODE: a requires-expression silently took the other branch.** Returned 50, now 7 as with clang and g++:

```cpp
struct L { int v; constexpr bool operator==(const L& o) const { return v == o.v; }
  friend constexpr bool operator!=(const L&, const L&) = default; };
template <class T> constexpr int pick() { if constexpr (requires(const T& a) { a != a; }) return 7; else return 50; }
int main() { return pick<L>(); }
```

**Spurious `-Wdefaulted-function-deleted`, now gone (WP-4943, folded in).**

```cpp
struct Y { bool operator==(const Y&) const = default; friend bool operator!=(const Y&, const Y&) = default; };
```

**x86 function versions.** Only the `default` version is a candidate, so passing over another version had the same effect. `1 == a` crashed the compiler when the `avx2` version was declared first, and was ambiguous with a better operator when it was declared last.

**An ill-formed operator template beside a valid operator.** It swapped the operands of the valid one, which drew a second error, or crashed the compiler when it was the only candidate.

## Every place that marked the last candidate

| place | on main |
|---|---|
| `oper.rs` `add_nonmember_oper` (functions), `add_member_opers` | wrong: this defect |
| `oper.rs` `add_reversed` | wrong: crash and false ambiguity with function versions; crash with an ill-formed template |
| `oper.rs`, the "found by argument-dependent lookup" mark of a reversed candidate | wrong written-references row (`how=adl routes=incomplete`) |
| `oper.rs`, the same mark of a template | wrong AST dump at level 19 |
| `call.rs`, unresolved call | wrong AST dump, both levels |
| `deduce_call.rs` `add_rewritten_template` | wrong at level 19: second error; AST dump says rewritten |
| `range_for.rs` | no wrong result possible: every candidate there gets the same mark |
| `call.rs` `add_template_candidate_with`, `add_arity_failed_candidate` | no program found: a specialization would have to be passed over, and neither a defaulted comparison nor a defaulted move can be a template; templates with several versions are rejected |

Putting back only the old mark in `add_member_opers` fails nine of the ten `nonmember-template-*` tests at level 19 and none at 22; with template deferral switched off as well, the same nine fail at 22. The tenth is the program that must stay rejected.

Each wrong place has a test. For the template mark in `oper.rs` and its twin in `call.rs` the program is itself ill-formed and its diagnostics do not change, only the AST dump, so `front_end.rs` pins the diagnostics and the dump at both levels.

## Compilers disagree

Both groups are recorded in `docs/status/deviations.md`.

1. **Comparison defaulted outside its class, operator found only by unqualified lookup.** kiln, g++ 14 and GCC 16.1 accept. clang 19 and 22 do only argument-dependent lookup for this form and reject; for the in-class form they do both. WP-5557's row now covers non-template classes.
2. **Rewritten comparison that kiln accepts with a warning when written out.** The defaulted operator is defined, with the same warning, as in clang 19 and 22.

| program | kiln, clang 19, 22 | g++ 14, GCC 16.1 |
|---|---|---|
| operator ambiguous with its own reversed form | accepted, warning | deleted |
| `!=` through an `==` that returns `int` | accepted, warning | accepted, no diagnostic |

By [over.match.best], [over.match.oper] and [class.compare.secondary] the operator would be deleted in both.

## Checked against the compilers

At levels 22 and 19, `-std=c++20` and `c++23`:

- **Which operator runs.** 295 programs: 59 ways to declare and find the primary operator, for each of the five secondary operators. All run the operator g++ 14 runs. In the IR (`-std=c++20`, x86_64 and aarch64 Linux targets), all 245 programs that clang accepts call the same functions as clang's; clang rejects the other 50 (group 1 above).
- **What must stay deleted.** 138 programs, among them no usable primary, ambiguous, inaccessible, deleted, wrong return type and unsatisfied constraint. Kiln accepts exactly the programs clang accepts.
- **All standard headers.** Diagnostics of the 12 all-headers units (libstdc++ 14, libc++ 19 and 22, `-Wall -Wextra -Wsystem-headers`) are identical to main's.
- **Library types.** A program that defaults `!=`, `<` and `>=` over strings, vectors, tuples, variants and durations loses main's errors and warnings and runs, in the same 12 configurations.
- **PCH, module and module image** builds give the textual build's answers.

Both sets are in `class.compare.secondary/` as `selected-operator*.cpp` and `validity-*.cpp`.

## Diagnostic text that still differs from clang

21 of the 138 programs, all of which also differ on main. In 6 the text is main's; in the other 15 this branch accepts and rejects what clang does. Each program ran at levels 22 and 19, C++20 and C++23, without `-W` flags, with the same result in all four. Follow-up: WP-5621.

| program | main | this branch | clang 22 and 19 | verdict: main, branch, clang |
|---|---|---|---|---|
| `!=` friend, no `==` at all | deleted: no viable 'operator==' for 'L' | **unchanged** | deleted: no viable 'operator==' for 'L' | reject, reject, reject |
| `<` friend, no `<=>` at all | deleted: no viable three-way comparison function for 'L' | **unchanged** | deleted: no viable three-way comparison function for 'L' | reject, reject, reject |
| `>=` friend, no `<=>` at all | deleted: no viable three-way comparison function for 'L' | **unchanged** | deleted: no viable three-way comparison function for 'L' | reject, reject, reject |
| `!=` friend, member and friend `==` ambiguous | deleted: "non-rewritten comparison function would be the best match" | deleted: implied comparison is ambiguous | deleted: implied comparison is ambiguous | reject, reject, reject |
| `<` friend, member and friend `<=>` ambiguous | deleted: "non-rewritten comparison function would be the best match" | deleted: implied comparison is ambiguous | deleted: implied comparison is ambiguous | reject, reject, reject |
| `>=` friend, member and friend `<=>` ambiguous | deleted: "non-rewritten comparison function would be the best match" | deleted: implied comparison is ambiguous | deleted: implied comparison is ambiguous | reject, reject, reject |
| `!=` friend, friend `==` deleted | deleted: would invoke a deleted comparison function | **unchanged** | deleted: would invoke a deleted comparison function | reject, reject, reject |
| `<` friend, friend `<=>` deleted | deleted: would invoke a deleted comparison function | **unchanged** | deleted: would invoke a deleted comparison function | reject, reject, reject |
| `>=` friend, friend `<=>` deleted | deleted: would invoke a deleted comparison function | **unchanged** | deleted: would invoke a deleted comparison function | reject, reject, reject |
| `!=` friend, member `==` deleted | deleted: "non-rewritten comparison function would be the best match" | deleted: would invoke a deleted comparison function | deleted: would invoke a deleted comparison function | reject, reject, reject |
| `<` friend, member `<=>` deleted | deleted: "non-rewritten comparison function would be the best match" | deleted: would invoke a deleted comparison function | deleted: would invoke a deleted comparison function | reject, reject, reject |
| `>=` friend, member `<=>` deleted | deleted: "non-rewritten comparison function would be the best match" | deleted: would invoke a deleted comparison function | deleted: would invoke a deleted comparison function | reject, reject, reject |
| `!=` friend in a class template, member `==` deleted | deleted: "non-rewritten comparison function would be the best match" | deleted: would invoke a deleted comparison function | deleted, no reason given | reject, reject, reject |
| `<` friend in a class template, member `<=>` deleted | deleted: "non-rewritten comparison function would be the best match" | deleted: would invoke a deleted comparison function | deleted, no reason given | reject, reject, reject |
| `>=` friend in a class template, member `<=>` deleted | deleted: "non-rewritten comparison function would be the best match" | deleted: would invoke a deleted comparison function | deleted, no reason given | reject, reject, reject |
| `<` member, `<=>` returns a class convertible to `bool` | deleted: "non-rewritten comparison function would be the best match" | no diagnostic | accepted; `-Wtautological-constant-compare`: is always false | reject, accept, accept |
| `>=` member, `<=>` returns a class convertible to `bool` | deleted: "non-rewritten comparison function would be the best match" | no diagnostic | accepted; `-Wtautological-constant-compare`: is always true | reject, accept, accept |
| `<` member, `<=>` returns another class | deleted: "non-rewritten comparison function would be the best match" | invalid operands to binary expression ('X' and 'int'); note: candidate function not viable: no known conversion from 'X' to 'const L' | invalid operands to binary expression ('X' and 'int'); note: while rewriting comparison as call to 'operator<=>' declared here | reject, reject, reject |
| `>=` member, `<=>` returns another class | deleted: "non-rewritten comparison function would be the best match" | invalid operands to binary expression ('X' and 'int'); note: candidate function not viable: no known conversion from 'X' to 'const L' | invalid operands to binary expression ('X' and 'int'); note: while rewriting comparison as call to 'operator<=>' declared here | reject, reject, reject |
| `<` member, `<=>` returns `void` | deleted: "non-rewritten comparison function would be the best match" | invalid operands to binary expression ('void' and 'int') | invalid operands to binary expression ('void' and 'int'); note: while rewriting comparison as call to 'operator<=>' declared here | reject, reject, reject |
| `>=` member, `<=>` returns `void` | deleted: "non-rewritten comparison function would be the best match" | invalid operands to binary expression ('void' and 'int') | invalid operands to binary expression ('void' and 'int'); note: while rewriting comparison as call to 'operator<=>' declared here | reject, reject, reject |

"deleted" is the reason in the note. In those 15 programs the error at the use differs too, on main as here: clang says "overload resolution selected deleted operator '!='" and lists candidates, kiln says "object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted" and repeats the reason.

The nine new reasons are the ones clang 22, clang 19 and g++ 14 give when the comparison is written out. `deleted-friend-reason.cpp` and `deleted-friend-reason-at-use.cpp` pin them at the definition and at the use. For the last six programs, a plain `a < b` lacks the same clang note or warning on main.

## Written references

A defaulted secondary comparison's row now names the operator found by unqualified lookup, with its route (`how=unqualified routes=ord(...)`). No existing golden moves; two are new: `token-less-cmp-secondary.refs` and `multiversion-skipped-version-routes.refs`.

**Orphan limit, 80 to 83.** The new test file `multiversion-skipped-version-routes.cpp` adds four written expressions that no walk reaches: the string literals of its `target("...")` attributes. They are the same with main's compiler: main's build of the gate, run on this file, prints the same four. Smallest program: `__attribute__((target("avx2"))) int f(int);`, orphan at 1:23. No orphan comes from the fix; WP-5647 closes the gap.

## Public API

None: no `pub` item is added, removed or changed.

## Format numbers

None: no snapshotted or imaged field changes.

## Cost

Median of five runs, `-fsyntax-only`, level 22, WP-5557's head then this branch:

| unit | instructions, `c++20` | instructions, `c++23` | peak RSS, `c++20` | peak RSS, `c++23` |
|---|---|---|---|---|
| all libstdc++ headers | +0.02% | +0.02% | +0.00% | +0.06% |
| all libc++ headers | +0.02% | +0.01% | +0.01% | +0.02% |
| 5,100 instantiated comparisons | -0.03% | +0.07% | -0.01% | -0.01% |

Against main, instructions rise by at most 0.30% (the last unit, `c++23`) and peak RSS by at most 0.32%.

## Tests and gates

Run on x86_64 Linux. "Merge" is a83b605c2, this branch's head, which merges WP-5557's final head 6f5a75ac8. "Main" is 15068a2d8, the commit both packages branch from.

On the merge:

- `cargo fmt --all --check`, `cargo xtask changelog --check`, `cargo xtask ci --step lints`: pass.
- `cargo test -p kiln_sema --lib`: 253 passed, 0 failed.
- `cargo test -p kiln_driver`: `--lib` 348 passed (4 ignored), `image_defaulted_cmp` 6, `written_refs_carry` 172, `pch_snapshot` 54, `written_ref_keys` 37 (2 ignored), `modules_bmi` 142, `front_end` 67 (1 ignored); 0 failed.
- `cargo test -p kiln_parse --no-fail-fast`, the whole crate: 1641 passed, 0 failed, 12 ignored; with `written_expr_completeness` at the new limit (12 passed, 1 ignored).
- `cargo test -p xtask`: 583 passed, 0 failed, 1 ignored.
- `xtask written-refs census --check --verify --suite conformance`: pass.
- Conformance, clang 22 as oracle: 10303 passed, 2 failed, 39 expected failures, 201 skipped. The 2 failures need LLVM 22's `lld`, which this machine does not have; main's compiler fails them too.
- Conformance at level 19, `KILN_ORACLE=19 cargo xtask test tests/conformance`: 10107 passed, 0 failed, 39 expected failures, 399 skipped. Corrected: an earlier version of this text gave 6 failures and 4 errors here. That run had passed `--oracle clang++-19` alone, which keeps LLVM 22's tools and libc++ 22's headers.
- `written_refs` conformance: `--bmi-kind 1` 51 passed, 1 skipped; `--bmi-kind 2` 52 passed; with `--bmi-image` 52 passed; with libc++ 19 headers 687 passed; 0 failed.
- Keys sweep over the whole conformance suite: 9862 passed, 0 failed, 683 skipped.
- The new tests' directories with clang itself as the compiler, 22 and 19: 0 failed.
- The 295 and 138 programs, the IR comparison, the library-types program, the PCH, module and module image builds, and the 12 all-headers units: as stated above.
- `cargo xtask extents`: 3497 units, 356591 compared, 0 mismatches; the recorded baseline is not checked on x86_64.
- **Dumps against main.** All 10544 conformance tests, each with its own arguments, at levels 22 and 19: the written-references dump, the same with keys, and the AST dump, with exit status and diagnostics. 92 tests differ. 52 are new in this branch or in WP-5557. In 39 the only difference is the compiler's own version, resource path or temporary file name. The last, `token-less-cmp-routes.cpp`, changes in the AST dump only, and the change is WP-5557's: the `==` inside a defaulted comparison is no longer marked `adl` when unqualified lookup finds it, and names its using-declaration, as a written `a == b` already does on main. clang has no `adl` there either.

Before the merge, not repeated:

- On eb3cc1e97: `cargo test -p kiln_driver`, `modules_image_using` 4 passed, `pch_decls` 99 passed.
- The cost was measured on d438ae42b against WP-5557's d71574d9a, its head at that time.

Keys-sweep ceilings: `nonmember-template-three-way-run.cpp` and its `-cxx23` twin get `unrecorded-selection=29` each, the count of `first-required-in-template-run.cpp`, which also includes `<compare>`. The other new tests need none.

Not run here: anything on aarch64 or macOS hosts. The per-test keys-sweep ceilings are checked on aarch64 only.

🤖 Generated with [Claude Code](https://claude.com/claude-code)


