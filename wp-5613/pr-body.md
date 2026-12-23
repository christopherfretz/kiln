WP-5613: three failures of the written-reference tables in a partial's arguments

With the tooling records on, kiln stopped on valid code in three ways. A fourth, found while probing the neighbours, has the cause of the third and is fixed with it. None happens with the records off, and they share no other cause.

| program | options | on main |
|---|---|---|
| closure with trailing `decltype(p->size)` in a partial's argument | keys and dump | stack overflow |
| `__builtin_offsetof(T, a)` in a partial's argument | dump | internal check failed: "dependent entry inside template argument list lies outside recorded arg-list span" |
| `^^T::size` in a partial's argument | keys and dump | internal check failed: "partial N has complete keys and a match miss" |
| a destructor name that fails in a requirement, in a function template's signature | keys and dump | internal check failed: "failed deduction attempt of 'f' buffered evidence but committed no key ..." |

"keys" is `-fkiln-written-ref-keys`, "dump" is `-fkiln-dump-written-refs`. All four fail at levels 22 and 19.

## Causes and fixes

**1. The overflow was a cycle, not deep recursion.** A closure in a partial's argument list belongs to that partial. A key's name prints the partial's arguments, these name the closure, and the closure's scope prints the arguments again.

```cpp
template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct has_size { static constexpr bool v = false; };
template <class T> struct has_size<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> { static constexpr bool v = true; };
int main() { return has_size<int>::v; }
```

A function mentioned in its own signature already prints a marker. The chain that finds it now also holds the declaration whose arguments are being printed, and the inner mention prints `<(enclosing arguments)>`. Lambdas nested 20, 60 and 120 deep in such an argument work.

**2. The offsetof record was wrong; the check was right.** The check that a partial is more specialized than its primary template substitutes the arguments with no instantiation open, so the member name was recorded a second time, after its argument list was closed. The substitution now calls `rebuild_builtin_offsetof`, which records nothing. Only the parse records a designator.

```cpp
template <class T, class = void> struct P { static constexpr bool v = false; };
template <class T> struct P<T, decltype((void)__builtin_offsetof(T, a))> { static constexpr bool v = true; };
```

**3 and 4. A name without a table entry cost the whole key.** `size` in `^^T::size`, and `~nope` in a requirement, have no entry that could hold the failed lookup. The attempt was marked and its key dropped, so the unit's other keys claimed to be complete. Now:

- a rejected partial match, and a failed or rejected deduction, commit their key with one miss (`unaccounted=1 failed cert=0`);
- a match that completes past `^^T::size` counts a miss too. Its key said `unaccounted=0 cert=1`, although nothing in the table says what `size` named;
- a match or deduction that completes past such a requirement commits no key, as before.

```cpp
template <class T> T dv();
struct S { using type = S; };
template <class T> constexpr auto f(int) -> decltype(sizeof(int[requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1])) { return 1; }
template <class T> constexpr int f(...) { return 0; }
int main() { return f<S>(0); }   // no key encloses the call
```

No check was relaxed. The failed key has the form every failed key has: the rows it reached, `fail=` with the diagnostic, and for a partial match a `failed` root slot for the argument that failed.

## Changed answers

No compile verdict, diagnostic or IR changes.

Keys, counts and bytes that change on existing input: **none**.

| input, keys and dump on | result against main |
|---|---|
| all libstdc++ 14 headers, C++20 and C++23, levels 22 and 19 | 4 dumps, 451003 to 508872 lines, byte-identical |
| all libc++ 19 and libc++ 22 headers, same settings | 8 dumps, 370221 to 432481 lines, byte-identical |
| conformance corpus of main, 10554 tests, level 22, x86_64 target | byte-identical |
| its 681 `written_refs` tests, level 19 on x86_64 and level 22 on aarch64 target | byte-identical |

What does change, in the new tests only: a dropped key is now a failed key with a miss, and the key of a match completed past a reflected name goes from `cert=1` to `cert=0`.

Public API: `kiln_ast::dump::AstNames::subst_function_frame` is now `subst_name_frame` (type `SubstNameFrame`, was `SubstFunctionFrame`). No format step: no table, PCH or image layout changes.

## Cost

Instructions of the unit with all libstdc++ headers, C++23, one run each: 10591.03 M on main, 10591.05 M here; with keys on, 15173.1 M and 15171.8 M.

## Neighbours probed

223 programs at both levels with the records off, the dump on, and keys and dump on: no crash, no failed check, and every exit code equals main's with the records off. They cover generic, nested and constrained lambdas and lambdas in default template arguments; offsetof with nested designators, subscripts and the macro; `^^` of members, types and templates; splices after `.` and `->`; destructor and conversion names. Each stands in a partial's argument, and the forms that lose a name also in function signatures, default template arguments and alias templates.

## Tests

- Five `written_refs` conformance tests with pinned tables: closure, offsetof, reflected name, and a requirement's name in a partial and in a deduction.
- `written_refs_partial_args` (driver): the programs as text, from a PCH and from a module image at levels 22 and 19, all with the same pinned rows. The comparison with the PCH leaves out the discarded-only marks, which a snapshot does not carry (spec/ast.md §18.14.14).
- A unit test for a poisoned deduction: it commits one miss, its repeat is the same key, and a key without that miss is marked `diverged`. It replaces the case that expected no key.

## Gates

Run on x86_64. The commit after the driver test adds only the ceilings; `cargo test -p xtask` and the lints ran with it.

- `cargo test -p kiln_sema --lib`: 252 passed, 0 failed
- `cargo test -p kiln_driver --lib`: 348 passed, 0 failed, 4 ignored (PCH format record included)
- `cargo test -p kiln_driver --test <name>`: `written_refs_partial_args` 4, `written_refs_carry` 171, `pch_snapshot` 54, `written_ref_keys` 37 passed (2 ignored), 0 failed
- `cargo test -p kiln_parse --no-fail-fast`: 90 binaries, 1641 passed, 0 failed, 12 ignored
- `cargo test -p xtask`: 583 passed, 0 failed, 1 ignored
- `cargo xtask ci --step lints` and `cargo fmt --check`: pass
- conformance `written_refs`: 688 passed, 0 failed with each of the clang 22 and clang 19 oracles; its module tests 51 passed and 1 skipped with `--bmi-kind 1`, 52 passed with `--bmi-kind 2`
- `--written-ref-keys-sweep` over all of `tests/conformance` (libc++ 19 headers, GCC 16.1): 9811 passed, 0 failed, 683 skipped, inside the x86_64 suite ceilings
- `cargo xtask extents`: 3466 units, 321026 compared, 0 mismatches (its recorded baseline is gated on aarch64 only)
- records off, main against this branch: IR and diagnostics of 1157 corpus files, 2 levels, 2 targets: 4624 comparisons equal, 4 differ, all of `driver.crash/ice-parse.cpp`, whose output also differs between two runs of main

Not run here: anything on aarch64 or macOS hardware. The per-test keys-sweep ceilings are checked on aarch64 only; the four new lines (4, 2, 3, 1) were measured on x86_64, where an existing test with the ceiling 54 counts 54. The five new tests are skipped when clang is the compiler under test, as they need kiln's options; clang 22 and clang 19 accept the four that are C++20.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
