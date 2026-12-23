# WP-5603 step 1: the record of a failed match attempt

Baseline: kiln main 15068a2d8 (release). Oracles: clang++ 22 (first), clang++ 19, g++ 14.2. Host x86_64. No product code was changed; every "probe" result comes from a throwaway build of the same commit, not committed.

Common flags of every dump, unless a line says otherwise:
`kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -fsyntax-only -fclang-compat=22 -fkiln-written-ref-keys -fkiln-dump-written-refs`

## 1. Answers

1. Both defects reproduce, on x86_64 and aarch64 targets and at both levels, with identical dumps.
2. Cause of (a), confirmed by a throwaway change: when the rebuilt member access is an error expression, the code that says what `->` applied returns "nothing" unless it finds an `operator->` call. No row is written, and the operator is charged. Only `->` does this. Every other operator writes an `(unresolved)` row.
3. Cause of (b), confirmed by a throwaway change: it is not specific to `new`. A slot of a partial match reads `failed` only if the substitution of that argument *returns* a failure. An expression that traps an error and still returns a node is stored as it is. 103 form/type pairs of the sweep do this; 52 of them hold an error node.
4. (b) has a second effect nobody had reported, and it changes verdicts: after such a slot kiln goes on to the next argument, where clang stops. If the next argument has a hard error, kiln rejects a program clang accepts (section 5). A fix of the record alone leaves this as it is.
5. All-headers units with keys on: **no line moves**, on libstdc++ 14, libc++ 19 and libc++ 22, C++20 and C++23, both levels. In the conformance corpus 11 of 10554 tests move, 6 of them `written_refs` tests with goldens.
6. Public API, table layout, snapshot format: no change needed (a reading: the fix uses existing row and slot kinds).

## 2. The four programs

```cpp
// miss_size
template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct has_size { static constexpr bool v = false; };
template <class T> struct has_size<T, decltype((void)dv<T *>()->size)> { static constexpr bool v = true; };
int main() { return has_size<S>::v + has_size<int>::v; }
```
`hit_size` is the same with `(*dv<T *>()).size`.
```cpp
// new_pointer
template <class T> T dv();
struct Agg { Agg(void *); };
template <class T, class = void> struct news { static constexpr bool v = false; };
template <class T> struct news<T, decltype((void)new T(dv<void *>()))> { static constexpr bool v = true; };
int main() { return news<Agg>::v + news<int>::v; }
```
`call_pointer` is the same with `decltype(dv<void (*)(T)>()(dv<void *>()))`.

All four return 1 under kiln (22 and 19), clang++ 22, clang++ 19 and g++ 14.2.

| program | key | baseline | probe with both fixes |
|---|---|---|---|
| miss_size | `<int, void>` | `rows=2 unaccounted=2 failed cert=0`, `unaccounted-silent=4:63 operator '->'`, `unaccounted-misses=1`; `spec-miss 4:63 ... frame=discarded-no-key` | row `4:63-4:65 operator '->' -> (builtin) ... how=builtin routes=none failed`; `rows=3 unaccounted=0 failed cert=1`; the spec-miss is gone |
| hit_size | `<int, void>` | complete, `*` has its row | no change |
| new_pointer | `<int, void>` | `root[1]=decltype((void)new int(...))` | `root[1]=failed` |
| call_pointer | `<int, void>` | `root[1]=failed` | no change |

The successful keys (`<S, void>`, `<Agg, void>`) do not change.

**Differences from the brief.** Every dump line quoted there is seen here. One reading is wrong: the spec-miss at 4:63 does not belong to the fitting key. A program that asks only for `has_size<S>` has no spec-miss and `rows=3 unaccounted=0 cert=1`; one that asks only for `has_size<int>` has it. It is the failed key's own miss, and it goes away with the row.

## 3. List (a): `->`

**What the list was derived from.** One function gives the operator rows of a rebuilt expression. It handles unary, binary, assignment, subscript, call, overloaded, rewritten, `new`, `delete`, `co_await` nodes, and three member forms (dependent member access, member access, pseudo-destructor). For the first group an error result gives an `(unresolved)` row. The three member forms share one path, and that path has the early return. So the missing row is `->` in those three forms, whatever the failure.

**Rules seen** (each has its `(*p).x` twin, always with a row for `*`; the full table is in appendix A):

| failure | `->` row today | with the probe |
|---|---|---|
| pointer to a class: no such member, ambiguous member, incomplete class, a type named as a member | missing, charged | `(builtin)` |
| pointer to a non-class (`int`, `void`, a function), or an array of one | missing, charged | `(builtin)` |
| pointer to a vector: bad component name | missing, charged | `(builtin)` |
| `->T::m`, `->template g<int>()`, `->operator int()`, member absent | missing, charged | `(builtin)` |
| `->~T()` with a type mismatch, `void`, an incomplete class | missing, charged | `(builtin)` |
| object not a pointer and not a class (`int`) | missing, charged | `(unresolved)` |
| class object: `operator->` deleted, not viable on a const object, circular, or ending in a class without one | missing, charged | `(unresolved)` |
| class object without `operator->`: no such member, or a pseudo-destructor | missing, charged | `(unresolved)` |
| class object without `operator->`, member exists (kiln suggests `.`) | `(unresolved)` | same |
| private or deleted member, private `operator->`, wrong number of arguments | present | same |
| `operator->` applied, then the member is absent | the selected functions | same |
| `a->b->c`: failure at the first `->` | first missing, second not charged | first `(builtin)`, second still absent |

- The same row is missing in every kind of key that substitutes the expression: partial match (class and variable), alias, default argument, deduction, parameter type, satisfaction. The probe adds it in all of them.
- `->*`, `.*`, `[]`, unary, binary, assignment, comparison, `&&`, shift, call, `new`, `delete` and folds always have a row when their own check fails. If an *operand* fails first the operator is not reached: no row and no charge. That is right.
- **A key that succeeds can gain a row.** For a partial whose argument is `requires { dv<T *>()->nope; }` matched against `false`, the requirement fails but the match succeeds. The probe adds the `->` row to that successful key. See ruling 3.
- `W2 -> W1 ->` where the second class has no `operator->`: the row is `(unresolved)`; the first selected function is not named.

**`->` forms that stay without a row, and are not charged (`cert=1`)**

| form | T | why |
|---|---|---|
| `dv<T *>()->template g<typename T::type>()` | no `type` | kiln substitutes template arguments, qualifier and conversion type *before* it applies `->` |
| `dv<T *>()->T::size` | `int` | same |
| `dv<T *>()->operator typename T::type()` | no `type` | same |
| `dv<W<T> &>()->template g<typename T::type>()` | no `type` | same; the overloaded `operator->` is not recorded either |
| `dv<T *>()->[:^^S::size:]` (C++26) | any failing | a splice is not in the list of operator nodes. It also has no row on *success*, where it is charged (`cert=0`) |

For the first four, kiln's record matches kiln's order, so a row would be a record after the failure point. But the order itself differs from the oracles. With an `operator->` whose body is a hard error:
```cpp
template <class T> T dv();
struct S { int size; template <class U> void g(); };
template <class T> struct BA { auto operator->() const { static_assert(sizeof(T *) == 0, "hard"); return (S *)0; } };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)(dv<BA<T> &>()->template g<typename T::nope>()))> { static constexpr int v = 1; };
constexpr int q = P<S>::v;
```
clang++ 22, clang++ 19 and g++ report the static assertion; kiln accepts. The same holds for `->T::nope::size` and `->operator typename T::nope()`.

**Where this list may not be complete.** The probe takes the object from the error expression's first operand; no form in the matrices or the corpus lacked one. Two early exits of the rebuild were read but not reached by a program: a using-declaration that expands to an empty pack, and a base lookup that changes between definition and instantiation. `co_await` operands were not probed.

## 4. List (b): what a failed slot holds

**What the list was derived from.** The root of a partial match is written in one place, from two sources: the written arguments, and the types of non-type parameters. The match itself is rejected when the count of trapped errors is not zero. So the exact condition for a wrong slot is "the count grew while this argument was substituted, and it returned a node". The probe build prints that for each slot, and for each rebuilt expression or type. I ran it over the matrices and over the 10554 conformance tests. The corpus found shapes my first matrix lacked (a `{}` or `{1, 2}` argument, abstract parameters); those were added.

**Summary** (the full table is in appendix B; `{...}` and `(...)` stand for the error node):

| the slot holds an error node | trapped error |
|---|---|
| `new T(x)` scalar; placement `new (p) T(x)` | conversion |
| `new T{x}`, `new T{}`, `new T{x, y}`, `new T[2]{{x}}` | conversion, no viable, deleted or private constructor, reference member |
| `f({x})`, `f(1, {})`, `f({1, 2})`, `f({{x}})`; also a member call and a function object | conversion, deleted, private, explicit or no viable constructor, non-const reference |
| `x = {y}` | deleted constructor |
| `T{}` with a reference member | uninitialized reference |
| `T(x)`, `(T)x`, `static_cast<T>(x)` | deleted destructor of the temporary |
| `!x`, `x && y`, `x || y` | deleted conversion function |
| any of these inside `sizeof`, `noexcept`, `?:`, a pack element, or a non-type argument | the same |

| the slot holds a complete tree with no error node | trapped error |
|---|---|
| `T::s`, `x.m`, `&T::m`, `T::f()`, `typename T::type`, `T::template tt<int>`, `IC<T::n>` | access |
| implicit conversions through a private function; casts to or from a private base | access |
| `x.~T()`, `delete p`, `throw x`, a temporary, a call returning by value | deleted or private destructor |
| `T{d}`, `new T{d}`, `IC<sizeof(T) - 5>` | narrowing |
| `T{.zz = 1}`, `T{1, 2}` on a scalar | unknown field, too many initializers |
| `new T(x)` | private `operator new` or `operator delete` |
| `T::d()` | deleted function |
| `++b` on `bool`, `void` to `...`, `__is_base_of(S, Incomplete)`, `noexcept(T::m)` | as named |

- `new T(x)` on a class with no viable, a deleted or a private constructor reads `failed` today. The braced form of the same `new` does not.
- **Other key kinds are clean for failed substitutions.** Alias, default argument, parameter type, deduction and satisfaction keys check the trapped count, or walk the tree, before they store a root. Each was probed with a failed `new`, a failed call and an access error.
- One other error root exists, on a *rejected* program: `temp.alias/cwg1430-template-template-parameter.cpp` has `alias:quote<one>::apply<pack<int>...> root[0]=<error type>`. The error there is a hard error, not a trapped one.
- **A failed attempt with no rows commits no key.** `P<T, decltype((void)(T(dv<void *>())))>` with a deleted destructor has no key at all. The sweep used an earlier argument with a row, so that every form shows its root.
- With the probe's slot check, no root of any kind holds an error node in 912 matrix programs (one of them crashes kiln with or without the probe: section 8, item 4).

**Where this list may not be complete.** The table of forms cannot be proved complete: each action in the compiler decides by itself whether it returns an error node. The *slot condition* does not depend on the form, and I recommend testing it, not the forms. Four forms gave no usable dump and are not in the table: compound literal, statement expression, an error inside a lambda body (a hard error), and `__builtin_offsetof`. A requirement that fails inside a `requires` expression is held in the root as `requires { }`; the tree walk may not enter it.

## 5. Kiln goes on after a failed slot; clang mostly stops

```cpp
template <class T> T dv();
template <class T> struct Hard { static_assert(sizeof(T) == 0, "hard"); using type = int; };
template <class T, class = void, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)(new T(dv<void *>()))), typename Hard<T>::type> { static constexpr int v = 1; };
int main() { return P<int>::v; }
```
clang++ 22, clang++ 19 and g++ accept (exit 0). Kiln at 22 and 19: `error: static assertion failed due to requirement 'sizeof(int) == 0': hard`. The failed-call twin (`dv<void (*)(T)>()(dv<void *>())`) is accepted by all.

I ran every form of appendix B this way, 104 runs:

| slot holds | clang 22 stops (accepts) | clang 22 goes on (hard error) |
|---|---|---|
| an error node | 49 | 3 (all a private constructor in braces or `{}`) |
| a complete tree | 15 | 37 |

Kiln goes on in all 104, so it rejects 64 programs that clang 22 accepts. Clang goes on after most access errors, narrowing, and private destructors. It stops after a deleted function or destructor, an unknown designated field, too many initializers for a scalar, a narrowing template argument, a private `operator new`, and a cast to a private base. The two private `operator delete` forms stop in 22 and go on in 19.

Four ways to fill the slot were measured:

| probe | roots | verdicts | rows of later arguments |
|---|---|---|---|
| **mark**: the slot reads `failed`, substitution goes on | all 103 `failed` | none change | kept |
| **tree**: an error node stops; a complete tree stays | 52 `failed` | as "both" (run on 5 of the forms, not on all 104) | gone after the stop |
| **both**: an error node stops, other errors are marked | all `failed` | 52 runs start to be accepted, 3 of them wrongly | gone after the stop |
| **stop**: any trapped error stops | all `failed` | all 104 accepted, 40 of them wrongly | gone |

No variant matches clang in every form, because the split follows clang's own actions, not whether kiln left an error node. "Mark", "both" and "stop" change no exit code in the conformance corpus; "tree" was not run there.

## 6. What moves

| input | baseline to probe (rows for `->` + slots marked) |
|---|---|
| libstdc++ 14, all headers, C++20 and C++23, levels 22 and 19 | 0 lines of 451003 to 508872 |
| libc++ 19 and 22, all headers, same settings | 0 lines of 370221 to 432481 |
| conformance corpus, 10554 tests, level 22, x86_64 | 11 tests; 36 failed keys: 15 gain a `->` row and go from `cert=0` to `cert=1`, 21 roots become `failed`; 5 spec-misses go |
| `written_refs` tests at 19 on x86_64, and at 22 and 19 on the aarch64 target | the same 6 tests, 27 failed keys, 15 rows, 12 roots |

- No successful key moved in the units or the corpus. The one successful key that gains a row is the `requires` case of section 3.
- The zero is real, not an empty unit: the libstdc++ unit has 282 failed partial keys at 22 and the libc++ units 216 (22) and 220 (19). In none is `->` charged, and the slot check found no trapped error in a stored slot in any of the 12 configurations. The headers alone instantiate little; a program that *uses* them can differ. `temp.deduct.call/libstdcxx-variant-assign-emplace-run.cpp` moves 4 roots (narrowing).
- Goldens to update: `extent-namespace-read-coverage`, `failed-attempt-access`, `failed-attempt-designator`, `pseudo-dtor-late-and-arrow-attempt`, `pseudo-dtor-void-t-attempt`, `subst-partial-designator`. The per-test counts in the census may fall for the two pseudo-destructor tests; the sweep that sets them was not run.
- **Key bytes.** Only failed keys. For (b) a root slot changes from `Args` to `Failed`. For (a) a row is added, the counts and `cert` change, and `fail=` gains `at=` where it had none (9 keys).
- **Spec.** §18.14.12 describes the missing `->` row as intended for pseudo-destructors (WP-5030): "no `->` row is recorded on the error expression, so the key ... keeps its `discarded-no-key` spec-miss". The fix overturns that sentence. §18.14.10 needs the general rule in place of its two special cases (WP-5119).

## 7. Rulings wanted

1. **Does `failed` also replace a complete tree without an error node?** The ruling so far says "`failed` whatever expression failed". That covers it, but it removes trees a reader can walk today (51 pairs). *Recommended: yes*; the condition is then one test, not a list.
2. **Mark the slot, or stop at it?** *Recommended: mark in this package.* It changes no verdict. The hard-error difference of section 5 is a separate defect that needs clang's rule per action, and later arguments' rows would then go.
3. **May the `->` row be added to a successful key whose nested requirement failed?** *Recommended: yes*; the same row for `*` is there today. It does break "no row of a successful attempt moves" to the letter.
4. **What row for `->` on something that is not a pointer?** *Recommended:* `(builtin)` for a pointer or array, `(unresolved)` for anything else, as other operators do.
5. **`->` after a failed template argument, qualifier or conversion type.** *Recommended: no row here*; record it only once kiln's order is corrected, as its own package.
6. **`new` rows.** `new T(x)` on a class names `(unresolved)` when the constructor fails, while `new int(x)` names the chosen `operator new`. *Recommended: leave both*; a slot-level fix touches neither.

## 8. Other defects seen, not in this package

1. A splice after `->` has no operator row, on success or failure (section 3).
2. `dv<T *>()->xy` on a vector pointer: the *successful* match commits no key and reports no miss.
3. In a `requires` expression, an operator whose operand failed is charged (`requires { &T::nope; }`: `unaccounted-silent ... operator '&'`; also `*`, `+`, `new`). Outside a requirement it is not. Operators in later requirements, never evaluated, are charged too.
4. Crash, keys on: `decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))` as a partial's argument overflows the stack.
5. Internal check failures: `__builtin_offsetof(T, a)` as such an argument with the dump on ("dependent entry inside template argument list lies outside recorded arg-list span"); `^^T::size` with keys on ("partial 168 has complete keys and a match miss").
6. Verdicts: kiln accepts `f(1, {})` for an abstract by-value parameter, clang and g++ reject it; kiln and g++ reject `void` passed to `...` in an unevaluated call, clang accepts it; kiln and g++ accept `delete` of a `void *`, clang rejects it in substitution.

## 9. Not run, not proved

- No aarch64 or macOS host, and no g++ 16. The aarch64 results are `--target` dumps on x86_64.
- No kiln test suite was run on the probe build, and no PCH or module replay.
- In the corpus, tests with a non-zero kiln exit (4915 of 10554, mostly expected errors) were compared on whatever they printed.
- Performance was not measured. The count comparison is one load per written argument.

## Appendix A: `->` in failed keys (level 22; level 19 is identical)

`charge` is `unaccounted=`. "same": the probe changes nothing. `dv<T>()` is a declared function template returning `T`.

| form | T | fails with | operator rows, baseline | charge | operator rows, probe |
|---|---|---|---|---|---|
| `dv<T *>()->size` | `Amb` | sema_ambiguous_member_types | none | 2 | `->` (builtin) |
| `dv<T *>()->size` | `Inc` | sema_member_reference_incomplete | none | 2 | `->` (builtin) |
| `dv<T *>()->size` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->size` | `Priv` | sema_access_member | `->` (builtin) | 0 | same |
| `dv<T *>()->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->size` | `void` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->f()` | `Del` | sema_use_deleted_function | `->` (builtin) | 0 | same |
| `dv<T *>()->f()` | `Inc` | sema_member_reference_incomplete | none | 2 | `->` (builtin) |
| `dv<T *>()->f()` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->f()` | `Priv` | sema_access_member | `->` (builtin) | 0 | same |
| `dv<T *>()->f()` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->f(1)` | `S` | sema_call_too_many_args | `->` (builtin) | 0 | same |
| `dv<T *>()->f(1)` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->template g<int>()` | `Del` | sema_ovl_deleted_member_call | `->` (builtin) | 0 | same |
| `dv<T *>()->template g<int>()` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->template g<int>()` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->template g<typename T::type>()` | `No` | sema_typename_nested_not_found | none | 0 | same |
| `dv<T *>()->T::size` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->T::size` | `Priv` | sema_access_member | `->` (builtin) | 0 | same |
| `dv<T *>()->T::size` | `int` | sema_nested_name_spec_non_tag | none | 0 | same |
| `dv<S *>()->T::size` | `No` | sema_no_member | none | 0 | same |
| `dv<S *>()->T::size` | `int` | sema_nested_name_spec_non_tag | none | 0 | same |
| `dv<T *>()->operator int()` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->operator int()` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->operator typename T::type()` | `No` | sema_typename_nested_not_found | none | 0 | same |
| `dv<T *>()->~T()` | `Del` | sema_use_deleted_function | `->` (builtin) | 0 | same |
| `dv<T *>()->~T()` | `Inc` | sema_member_reference_incomplete | none | 2 | `->` (builtin) |
| `dv<T *>()->~T()` | `void` | sema_pseudo_dtor_base_not_scalar | none | 2 | `->` (builtin) |
| `dv<T *>()->~S()` | `No` | sema_dtor_type_mismatch | none | 2 | `->` (builtin) |
| `dv<T *>()->~S()` | `int` | sema_pseudo_dtor_type_mismatch | none | 2 | `->` (builtin) |
| `dv<T &>()->size` | `No *` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T &>()->size` | `No` | sema_member_reference_suggestion | none | 2 | `->` (unresolved) |
| `dv<T &>()->size` | `Priv *` | sema_access_member | `->` (builtin) | 0 | same |
| `dv<T &>()->size` | `S` | sema_member_reference_suggestion | `->` (unresolved) | 0 | same |
| `dv<T &>()->size` | `W2Bad` | sema_operator_arrow_not_pointer | none | 2 | `->` (unresolved) |
| `dv<T &>()->size` | `WInt` | sema_member_reference_struct_union | `->` WInt::operator->@9:20 | 0 | same |
| `dv<T &>()->size` | `WNo` | sema_no_member | `->` WNo::operator->@10:18 | 0 | same |
| `dv<T &>()->size` | `int *` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T &>()->size` | `int` | sema_operator_arrow_not_pointer | none | 2 | `->` (unresolved) |
| `dv<T &>()->f()` | `No *` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T &>()->f()` | `No` | sema_member_reference_suggestion | none | 2 | `->` (unresolved) |
| `dv<T &>()->f()` | `Priv *` | sema_access_member | `->` (builtin) | 0 | same |
| `dv<T &>()->f()` | `S` | sema_member_reference_suggestion | `->` (unresolved) | 0 | same |
| `dv<T &>()->f()` | `W2Bad` | sema_operator_arrow_not_pointer | none | 2 | `->` (unresolved) |
| `dv<T &>()->f()` | `WInt` | sema_member_reference_struct_union | `->` WInt::operator->@9:20 | 0 | same |
| `dv<T &>()->f()` | `WNo` | sema_no_member | `->` WNo::operator->@10:18 | 0 | same |
| `dv<T &>()->f()` | `int *` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T &>()->f()` | `int` | sema_operator_arrow_not_pointer | none | 2 | `->` (unresolved) |
| `dv<T &>()->template g<typename T::type>()` | `W` | sema_typename_nested_not_found | none | 0 | same |
| `dv<T &>()->~S()` | `WInt` | sema_pseudo_dtor_type_mismatch | `->` WInt::operator->@9:20 | 0 | same |
| `dv<T &>()->~S()` | `WNo` | sema_dtor_type_mismatch | `->` WNo::operator->@10:18 | 0 | same |
| `dv<T &>()->~S()` | `int *` | sema_pseudo_dtor_type_mismatch | none | 2 | `->` (builtin) |
| `dv<T *>()->*dv<int S::*>()` | `No` | sema_ptrmem_lhs_incompatible | `->*` (unresolved) | 0 | same |
| `dv<T *>()->*dv<int S::*>()` | `int` | sema_ptrmem_lhs_incompatible | `->*` (unresolved) | 0 | same |
| `dv<T *>()->*&T::size` | `No` | sema_no_member | none | 0 | same |
| `(dv<T *>()->*&T::f)(1)` | `No` | sema_no_member | none | 0 | same |
| `(dv<T *>()->*&T::f)(1)` | `S` | sema_call_too_many_args | `&` (builtin), `->*` (builtin), `(` (unresolved) | 0 | same |
| `(dv<T &>() + 1)->size` | `No *` | sema_no_member | `+` (builtin) | 2 | `+` (builtin), `->` (builtin) |
| `(dv<T &>() + 1)->size` | `int *` | sema_member_reference_struct_union | `+` (builtin) | 2 | `+` (builtin), `->` (builtin) |
| `(dv<T &>() + 1)->size` | `int` | sema_operator_arrow_not_pointer | `+` (builtin) | 2 | `+` (builtin), `->` (unresolved) |
| `(dv<T *>()->size , ...)` | `void, pack<S, int>...` | sema_member_reference_struct_union | `->` (builtin) | 1 | same |
| `(dv<T *>()->size , ...)` | `void, pack<int, S>...` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->[:^^S::size:]` | `No` | sema_splice_not_member | none | 0 | same |
| `dv<T *>()->[:^^S::size:]` | `int` | sema_member_reference_struct_union | none | 0 | same |
| `decltype((void)(dv<T *>()->size));` | `int` | sema_member_reference_struct_union | none | 1 | `->` (builtin) |
| `decltype((void)(dv<T *>()->size))> int f(int) { return 1; }` | `-0, type-parameter-0-1><int>#default1/e1` | sema_member_reference_struct_union | none | 1 | `->` (builtin) |
| `decltype((void)(dv<T *>()->size), 1) { return 1; }` | `te<type-parameter-0-0><int>#signature/e1` | sema_member_reference_struct_union | none | 1 | `->` (builtin) |
| `decltype((void)(dv<T *>()->size), 1) N> struct Q { };` | `nttp-type:Q@13:67<int>#1` | sema_member_reference_struct_union | none | 1 | `->` (builtin) |
| `requires { dv<T *>()->size; };` | `int` | - | none | 1 | `->` (builtin) |
| `sizeof(dv<T *>()->size) != 0;` | `int` | - | none | 1 | `->` (builtin) |
| `requires { dv<T *>()->size; }> { static constexpr int v = 1; };` | `int, true` | mismatch | none | 2 | `->` (builtin) |
| `decltype((void)(dv<T *>()->size), 1) N> struct P<T, N> { static constexpr int v = 1; };` | `int, 1` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `decltype((void)(dv<T *>()->size))> = 1;` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->next->size` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->next->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->nope->size` | `S` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->nope->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->next[0].size` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `((dv<T *>()))->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->xy` | `S` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->xy` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->zq9` | `int __attribute__((ext_vector_type(4)))` | sema_ext_vector_component_name_illegal | none | 2 | `->` (builtin) |
| `dv<T *>()->zq9` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->~Id<T>()` | `void` | sema_pseudo_dtor_base_not_scalar | none | 2 | `->` (builtin) |
| `dv<T *>()->~decltype(dv<T>())()` | `void` | sema_pseudo_dtor_base_not_scalar | none | 2 | `->` (builtin) |
| `dv<T *>()->st` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->st` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->e1` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->e1` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->I` | `No` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->I` | `S` | sema_member_type_via_access | none | 2 | `->` (builtin) |
| `dv<T *>()->operator->()` | `S` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->operator->()` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T>()->size` | `DelArrow` | sema_ovl_deleted_oper | none | 2 | `->` (unresolved) |
| `dv<T>()->size` | `Loop` | sema_circular_arrow | none | 2 | `->` (unresolved) |
| `dv<T>()->size` | `No *` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T>()->size` | `PrivArrow` | sema_access_member | `->` PrivArrow::operator->@4:117 | 0 | same |
| `dv<T>()->size` | `Prv *` | sema_access_member | `->` (builtin) | 0 | same |
| `dv<T>()->size` | `S` | sema_member_reference_suggestion | `->` (unresolved) | 0 | same |
| `dv<T>()->size` | `int *` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T>()->size` | `int` | sema_operator_arrow_not_pointer | none | 2 | `->` (unresolved) |
| `dv<const T &>()->size` | `NonConst` | sema_ovl_no_viable_oper | none | 2 | `->` (unresolved) |
| `dv<T *>()->size` | `void ()` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T &>()->size` | `int[2]` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T &>()->size` | `void ()` | sema_member_reference_struct_union | none | 2 | `->` (unresolved) |
| `sizeof(dv<T *>()->size)` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `sizeof dv<T *>()->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `noexcept(dv<T *>()->f())` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<bool>() ? dv<T *>()->size : 0` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<void (*)(int)>()(dv<T *>()->size)` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->next[dv<T *>()->nope]` | `S` | sema_no_member | `->` (builtin) | 2 | `->` (builtin), `->` (builtin) |
| `dv<T *>()->next[dv<T *>()->nope]` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->size + dv<T *>()->nope` | `S` | sema_no_member | `->` (builtin) | 2 | `->` (builtin), `->` (builtin) |
| `dv<T *>()->size + dv<T *>()->nope` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `&dv<T *>()->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `new int(dv<T *>()->size)` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `Id<int>{dv<T *>()->size}` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `(int)dv<T *>()->size` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `dv<T *>()->template g<T>` | `S` | sema_bound_member_not_called | `->` (builtin) | 2 | same |
| `dv<T *>()->template g<T>` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `(dv<T *>()->*dv<int S::*>()) + dv<T *>()->size` | `int` | sema_ptrmem_lhs_incompatible | `->*` (unresolved) | 0 | same |
| `dv<T *>()->operator T` | `S` | sema_no_member | none | 2 | `->` (builtin) |
| `dv<T *>()->operator T` | `int` | sema_member_reference_struct_union | none | 2 | `->` (builtin) |
| `const_cast<T *>(dv<const T *>())->size` | `int` | sema_member_reference_struct_union | none | 0 | same |
| `decltype((void)p->size, 1) { return 1; }` | `te<type-parameter-0-0><int>#signature/e1` | sema_member_reference_struct_union | none | 0 | same |
| `requires (T *p) { p->size; };` | `int` | - | none | 0 | same |
| `requires (T *p) { { p->size } -> Same<int &>; };` | `int` | - | none | 0 | same |
| `sizeof(((U *)0)->size) != 0) Q(U); Q(...); };` | `template<type-parameter-0-0><No>#post/e0` | sema_no_member | none | 0 | same |
| `decltype(dv<T *>()->size)> G(T) -> G<T *>; template <class T> G(T, int = 0) -> G<int>;` | `0-0, type-parameter-0-1><No>#default1/e0` | sema_no_member | none | 1 | `->` (builtin) |
| `requires (sizeof(dv<T *>()->size) == 4) constexpr int f(int) { return 1; } template <class T> constexpr int f(...) { return 0; }` | `int` | - | none | 1 | `->` (builtin) |

## Appendix B: slots that do not read `failed` today

"clang 22 stops": whether clang skips the next argument (section 5). Types are small classes named for their trait: `DC` deleted constructor, `PC` private constructor, `ND`/`NP` deleted/private destructor, `CnvD`/`CnvP` deleted/private conversion to `int`, `AggI` two `int`s, `Agg` constructible from `void *`, `Ref` a reference member, `PStat` private members, `Ex` an explicit constructor.

| form | T | trapped error | root today | error node | clang 22 stops at the slot |
|---|---|---|---|---|---|
| `new T(dv<void *>())` | `int` | init_conversion_failed | `new int(...)` | yes | yes |
| `new T(dv<void *>())` | `int *` | init_conversion_failed | `new int *(...)` | yes | yes |
| `new T(dv<void *>())` | `Sc` | init_conversion_failed | `new Sc(...)` | yes | yes |
| `new T(dv<void *>())` | `NewPriv` | access_member | `new NewPriv(dv<void *>())` | no | yes |
| `new T(dv<void *>())` | `DelPriv` | access_member | `new DelPriv(dv<void *>())` | no | yes |
| `new T{dv<void *>()}` | `int` | init_conversion_failed | `new int{...}` | yes | yes |
| `new T{dv<void *>()}` | `int *` | init_conversion_failed | `new int *{...}` | yes | yes |
| `new T{dv<void *>()}` | `bool` | init_list_type_narrowing | `new bool{dv<void *>()}` | no | no |
| `new T{dv<void *>()}` | `Sc` | init_conversion_failed | `new Sc{...}` | yes | yes |
| `new T{dv<void *>()}` | `AggI` | init_conversion_failed | `new AggI{...}` | yes | yes |
| `new T{dv<void *>()}` | `DC` | call_deleted_ctor | `new DC{...}` | yes | yes |
| `new T{dv<void *>()}` | `PC` | access_ctor | `new PC{...}` | yes | no |
| `new T{dv<void *>()}` | `Ref` | lvalue_ref_bind_to_temporary | `new Ref{...}` | yes | yes |
| `new T{dv<void *>()}` | `NewPriv` | access_member | `new NewPriv{{dv<void *>()}}` | no | yes |
| `new T{dv<void *>()}` | `DelPriv` | access_member | `new DelPriv{{dv<void *>()}}` | no | yes |
| `new T{}` | `Agg` | ovl_no_viable_ctor | `new Agg{...}` | yes | yes |
| `new T{}` | `DC` | call_deleted_ctor | `new DC{...}` | yes | yes |
| `new T{}` | `PC` | access_ctor | `new PC{...}` | yes | no |
| `new T{}` | `ND` | ovl_no_viable_ctor | `new ND{...}` | yes | yes |
| `new T{}` | `NP` | ovl_no_viable_ctor | `new NP{...}` | yes | yes |
| `new T{}` | `Ref` | init_reference_member_uninitialized | `new Ref{...}` | yes | yes |
| `new T{}` | `NewPriv` | access_member | `new NewPriv{...}` | yes | yes |
| `new T{}` | `DelPriv` | access_member | `new DelPriv{...}` | yes | yes |
| `new T{dv<void *>(), dv<void *>()}` | `int` | init_conversion_failed | `new int{...}` | yes | yes |
| `new T{dv<void *>(), dv<void *>()}` | `AggI` | init_conversion_failed | `new AggI{...}` | yes | yes |
| `new T{dv<void *>(), dv<void *>()}` | `Agg` | ovl_no_viable_ctor | `new Agg{...}` | yes | yes |
| `new T{dv<void *>(), dv<void *>()}` | `Arr` | init_conversion_failed | `new Arr{...}` | yes | yes |
| `new int[dv<T>()]` | `CnvP` | access_member | `new int[dv<CnvP>().operator int()]` | no | no |
| `new (dv<void *>()) T(dv<void *>())` | `int` | init_conversion_failed | `new (dv<void *>()) int(...)` | yes | yes |
| `T(dv<void *>())` | `ND` | use_deleted_function | `ND(...)` | yes | yes |
| `T(dv<void *>())` | `NP` | temp_dtor_access | `NP(dv<void *>())` | no | no |
| `T{dv<void *>()}` | `bool` | init_list_type_narrowing | `bool{dv<void *>()}` | no | no |
| `T{dv<void *>()}` | `NP` | temp_dtor_access | `NP{dv<void *>()}` | no | no |
| `T{}` | `Ref` | init_reference_member_uninitialized | `Ref{...}` | yes | yes |
| `T{dv<double>()}` | `int` | init_list_type_narrowing | `int{dv<double>()}` | no | no |
| `T{dv<double>()}` | `AggI` | init_list_type_narrowing | `AggI{dv<double>(), ...}` | no | no |
| `T{.zz = 1}` | `AggI` | field_designator_unknown | `AggI{..., ...}` | no | yes |
| `T{.zz = 1}` | `S` | field_designator_unknown | `S{...}` | no | yes |
| `throw dv<T>()` | `NP &` | throw_object_dtor_access | `...` | no | no |
| `sizeof(new T(dv<void *>()))` | `int` | init_conversion_failed | `sizeof (new int(...))` | yes | yes |
| `noexcept(new T(dv<void *>()))` | `int` | init_conversion_failed | `noexcept(new int(...))` | yes | yes |
| `dv<T>() ? 1 : 2` | `CnvP` | access_member | `dv<CnvP>().operator int() ? 1 : 2` | no | no |
| `dv<bool>() ? new T(dv<void *>()) : new T(dv<void *>())` | `int` | init_conversion_failed | `dv<bool>() ? new int(...) : new int(...)` | yes | yes |
| `dv<void (*)(T)>()({dv<void *>()})` | `int` | init_conversion_failed | `dv<void (*)(int)>()(...)` | yes | yes |
| `dv<void (*)(T)>()({dv<void *>()})` | `AggI` | init_conversion_failed | `dv<void (*)(AggI)>()(...)` | yes | yes |
| `dv<void (*)(T)>()({dv<void *>()})` | `Ex` | ctor_explicit_copy_list | `dv<void (*)(Ex)>()(...)` | yes | yes |
| `dv<void (*)(T)>()({dv<void *>()})` | `DC` | call_deleted_ctor | `dv<void (*)(DC)>()(...)` | yes | yes |
| `dv<void (*)(...)>()(dv<T>())` | `NP` | temp_dtor_access | `dv<void (*)(...)>()(dv<NP>())` | no | no |
| `dv<void (*)(...)>()(dv<T>())` | `void` | cannot_pass_to_vararg | `dv<void (*)(...)>()(dv<void>())` | no | no |
| `T::sf()` | `PStat` | access_member | `PStat::sf()` | no | no |
| `T::d()` | `DefA` | use_deleted_function | `DefA::d()` | no | yes |
| `dv<T &>().mf()` | `PStat` | access_member | `dv<PStat &>().mf()` | no | no |
| `dv<void (*)(int)>()(dv<T>())` | `CnvP` | access_member | `dv<void (*)(int)>()(dv<CnvP>().operator int())` | no | no |
| `T::s` | `PStat` | access_member | `PStat::s` | no | no |
| `dv<T &>().m` | `PStat` | access_member | `dv<PStat &>().m` | no | no |
| `&T::m` | `PStat` | access_member | `&PStat::m` | no | no |
| `&T::mf` | `PStat` | access_member | `&PStat::mf` | no | no |
| `T::e` | `PStat` | access_member | `PStat::e` | no | no |
| `dv<int *>() + dv<T>()` | `CnvP` | access_member | `dv<int *>() + dv<CnvP>().operator int()` | no | no |
| `dv<T>() && true` | `CnvD` | conv_deleted_ctor | `... && true` | yes | yes |
| `dv<T>() && true` | `CnvP` | access_member | `dv<CnvP>().operator int() && true` | no | no |
| `dv<int *>()[dv<T>()]` | `CnvP` | access_member | `dv<int *>()[dv<CnvP>().operator int()]` | no | no |
| `delete dv<T *>()` | `NP` | access_dtor | `delete dv<NP *>()` | no | no |
| `dv<T &>().~T()` | `ND` | use_deleted_function | `dv<ND &>().~ND()` | no | yes |
| `dv<T &>().~T()` | `NP` | access_member | `dv<NP &>().~NP()` | no | no |
| `__is_base_of(S, T)` | `Inc` | incomplete_type_trait | `__is_base_of(S, Inc)` | no | no |
| `vt<typename T::type>` | `PStat` | access_member | `vt<typename PStat::type>` | no | no |
| `vt<typename T::template tt<int>>` | `PStat` | access_member | `vt<typename PStat::template tt<int>>` | no | no |
| `vt<IC<T::size>>` | `PC2` | access_member | `vt<IC<PC2::size>>` | no | no |
| `vt<IC<sizeof(T) - 5>>` | `int` | cce_narrowing_value | `vt<IC<sizeof(int) - 5>>` | no | yes |
| `vt<void() noexcept(T::size)>` | `S` | invalid_nonstatic_member_use | `vt<void () noexcept(false)>` | no | yes |
| `dv<void (*)(int, T)>()(1, {})` | `DC` | call_deleted_ctor | `dv<void (*)(int, DC)>()(1, ...)` | yes | yes |
| `dv<void (*)(int, T)>()(1, {})` | `PC` | access_ctor | `dv<void (*)(int, PC)>()(1, ...)` | yes | no |
| `dv<void (*)(int, T)>()(1, {})` | `Agg` | ovl_no_viable_ctor | `dv<void (*)(int, Agg)>()(1, ...)` | yes | yes |
| `dv<void (*)(T &)>()({1, 2})` | `AggI` | lvalue_ref_bind_to_initlist | `dv<void (*)(AggI &)>()(...)` | yes | yes |
| `dv<void (*)(T &)>()({1, 2})` | `int` | lvalue_ref_bind_to_initlist | `dv<void (*)(int &)>()(...)` | yes | yes |
| `dv<void (*)(T &)>()({1, 2})` | `const int` | excess_initializers | `dv<void (*)(const int &)>()({1})` | no | yes |
| `dv<void (*)(T &)>()({})` | `AggI` | lvalue_ref_bind_to_initlist | `dv<void (*)(AggI &)>()(...)` | yes | yes |
| `dv<void (*)(T &)>()({})` | `int` | lvalue_ref_bind_to_initlist | `dv<void (*)(int &)>()(...)` | yes | yes |
| `dv<void (*)(T &)>()({})` | `const Agg` | ovl_no_viable_ctor | `dv<void (*)(const Agg &)>()(...)` | yes | yes |
| `dv<void (*)(T &&)>()({{dv<void *>()}})` | `AggI` | init_conversion_failed | `dv<void (*)(AggI &&)>()(...)` | yes | yes |
| `dv<void (*)(T &&)>()({{dv<void *>()}})` | `int` | many_braces_around_scalar | `dv<void (*)(int &&)>()(...)` | yes | yes |
| `dv<T &>() = {dv<void *>()}` | `DC` | call_deleted_ctor | `dv<DC &>() = ...` | yes | yes |
| `dv<T &>()({dv<void *>()})` | `Fd` | call_deleted_ctor | `dv<Fd &>()(...)` | yes | yes |
| `dv<T &>().m({dv<void *>()})` | `Md` | call_deleted_ctor | `dv<Md &>().m(...)` | yes | yes |
| `new T({dv<void *>()})` | `int` | list_init_in_parens | `new int(...)` | yes | yes |
| `static_cast<T>(dv<void *>())` | `ND` | use_deleted_function | `static_cast<ND>(...)` | yes | yes |
| `static_cast<T>(dv<void *>())` | `NP` | temp_dtor_access | `static_cast<NP>(dv<void *>())` | no | no |
| `(T)dv<void *>()` | `ND` | use_deleted_function | `(ND)...` | yes | yes |
| `(T)dv<void *>()` | `NP` | temp_dtor_access | `(NP)dv<void *>()` | no | no |
| `dv<T (*)()>()()` | `ND` | use_deleted_function | `dv<ND (*)()>()()` | no | yes |
| `dv<T (*)()>()()` | `NP` | temp_dtor_access | `dv<NP (*)()>()()` | no | no |
| `(dv<T (*)()>()(), 1)` | `ND` | use_deleted_function | `(dv<ND (*)()>()() , 1)` | no | yes |
| `(dv<T (*)()>()(), 1)` | `NP` | temp_dtor_access | `(dv<NP (*)()>()() , 1)` | no | no |
| `dv<void (*)(T)>()(dv<void *>())` | `NP` | temp_dtor_access | `dv<void (*)(NP)>()(dv<void *>())` | no | no |
| `!dv<T>()` | `CnvD` | conv_deleted_ctor | `!...` | yes | yes |
| `!dv<T>()` | `CnvP` | access_member | `!dv<CnvP>().operator int()` | no | no |
| `dv<T>() \|\| true` | `CnvD` | conv_deleted_ctor | `... \|\| true` | yes | yes |
| `dv<T>() \|\| true` | `CnvP` | access_member | `dv<CnvP>().operator int() \|\| true` | no | no |
| `new T[2]{{dv<void *>()}}` | `Agg` | ovl_no_viable_ctor | `new Agg[2]{{dv<void *>()}}` | yes | yes |
| `T{1, 2}` | `int` | excess_initializers | `int{1}` | no | yes |
| `static_cast<S *>(dv<T *>())` | `PB` | access_base_conv | `static_cast<S *>(dv<PB *>())` | no | yes |
| `++dv<T &>()` | `bool` | increment_bool | `++dv<bool &>()` | no | no |

### Forms and types whose slot reads `failed` today

- `new T(dv<void *>())`: `AggI`, `Abs`, `DC`, `PC`, `Ref`, `Inc`, `int &`, `int[2]`, `void`, `PNew`, `NewDel`, `DelDel`
- `new T{dv<void *>()}`: `Abs`, `Inc`, `int &`, `int[2]`, `void`, `PNew`, `NewDel`, `DelDel`
- `new T`: `Agg`, `Abs`, `DC`, `PC`, `ND`, `NP`, `Ref`, `Inc`, `int &`, `void`, `PNew`, `NewDel`, `NewPriv`, `DelDel`, `DelPriv`, `const int`
- `new T()`: `Agg`, `Abs`, `DC`, `PC`, `ND`, `NP`, `Ref`, `Inc`, `int &`, `void`, `PNew`, `NewDel`, `NewPriv`, `DelDel`, `DelPriv`
- `new T{}`: `Abs`, `Inc`, `int &`, `void`, `PNew`, `NewDel`, `DelDel`
- `new T(dv<void *>(), dv<void *>())`: `int`, `AggI`, `Agg`, `Arr`
- `new T[2]{dv<void *>(), dv<void *>()}`: `int`, `AggI`, `DC`
- `new T[2](dv<void *>(), dv<void *>())`: `int`, `AggI`, `DC`
- `new T[2]`: `Agg`, `DC`, `NewDel`, `Abs`, `Inc`
- `new int[dv<T>()]`: `Agg`, `void *`, `Sc`, `CnvD`
- `new T[sizeof(T) - 5]`: `int`, `char`
- `new (dv<T>()) int`: `int`, `S`
- `new (dv<void *>()) T(dv<void *>())`: `AggI`, `DC`
- `new auto(dv<T>())`: `Inc`, `void`
- `T(dv<void *>())`: `int`, `Sc`, `AggI`, `Abs`, `DC`, `PC`, `Ref`, `Inc`, `int &`, `int[2]`
- `T()`: `Agg`, `Abs`, `DC`, `PC`, `ND`, `NP`, `Ref`, `Inc`, `int &`, `int[2]`
- `T(dv<void *>(), dv<void *>())`: `Agg`, `int`, `AggI`, `Arr`
- `T{dv<void *>()}`: `int`, `int *`, `Sc`, `AggI`, `Abs`, `DC`, `PC`, `ND`, `Ref`, `Inc`, `int &`, `int[2]`, `void`
- `T{}`: `Agg`, `Abs`, `DC`, `PC`, `ND`, `NP`, `Inc`, `int &`
- `T{dv<void *>(), dv<void *>()}`: `Agg`, `int`, `AggI`, `Arr`
- `T{dv<double>()}`: `Agg`
- `T{{dv<void *>()}, {dv<void *>()}}`: `AggI`, `Arr`, `Agg`
- `T{.a = dv<void *>()}`: `AggI`, `Agg`, `Arr`
- `(T)dv<S>()`: `Agg`, `void *`, `Sc`, `Inc`, `No`
- `static_cast<T>(dv<S>())`: `Agg`, `void *`, `Sc`, `Inc`, `No`
- `static_cast<T>(dv<int *>())`: `int`, `char *`
- `reinterpret_cast<T>(dv<int *>())`: `char`, `S`
- `const_cast<T>(dv<const int *>())`: `char *`, `int`
- `dynamic_cast<T>(dv<S *>())`: `Poly *`, `int *`, `void *`
- `__builtin_bit_cast(T, 1)`: `char`, `Agg`, `Poly`
- `throw dv<T>()`: `void`, `Abs &`, `Inc &`
- `[x = T(dv<void *>())] { return 0; }`: `int`
- `sizeof(T)`: `void`, `Inc`, `void()`
- `sizeof dv<T>()`: `Inc &`, `void`, `void (&)()`
- `sizeof dv<T>().b`: `Bits`, `S`
- `sizeof(T(dv<void *>()))`: `int`
- `alignof(T)`: `void`, `Inc`, `void()`
- `noexcept(T{dv<void *>()})`: `int`
- `dv<bool>() ? dv<T>() : dv<int *>()`: `S`, `char *`, `int`
- `dv<T>() ? 1 : 2`: `No`, `Agg`, `CnvD`
- `dv<T>() ?: dv<int *>()`: `S`, `char *`
- `dv<void (*)(T)>()(dv<void *>())`: `int`, `DC`, `PC`, `Abs`, `ND`
- `T::sf()`: `S`
- `T::d()`: `S`
- `dv<T &>().mf()`: `S`
- `dv<void (*)(int)>()(dv<T>())`: `CnvD`
- `T::s`: `S`
- `dv<T &>().m`: `S`
- `&T::m`: `S`
- `T::e`: `S`
- `&dv<T &>().b`: `Bits`, `S`
- `T::m`: `S`
- `dv<T &>() = dv<T &>()`: `Ref`, `const int`
- `dv<int *>() + dv<T>()`: `CnvD`
- `dv<T *>() < dv<int *>()`: `char`, `S`
- `dv<int *>()[dv<T>()]`: `CnvD`, `double`
- `delete dv<T *>()`: `ND`, `DelDel`, `DelPriv`, `void()`
- `typeid(T)`: `Inc`
- `__is_constructible(T, int)`: `Inc`
- `_Generic(dv<T>(), int: 1, long: 2)`: `char`
- `__builtin_choose_expr(sizeof(T) == 4, 1, T(dv<void *>()))`: `int`
- `__builtin_addressof(dv<T>())`: `int`
- `__atomic_load_n(dv<T>(), 0)`: `S *`, `int`
- `__builtin_shufflevector(dv<T>(), dv<T>(), 0, 1)`: `int`
- `__builtin_convertvector(dv<T>(), V4)`: `int`
- `dv<T>().xy`: `S`
- `__builtin_va_arg(dv<__builtin_va_list &>(), T)`: `Inc`, `void`
- `CBox<T>()`: `S`
- `vt<typename T::type>`: `No`
- `vt<typename T::template tt<int>>`: `S`
- `vt<T *>`: `int &`
- `vt<T &>`: `void`
- `vt<T[3]>`: `void`, `int &`, `void()`, `Abs`
- `vt<int[sizeof(T) - 4]>`: `int`
- `vt<int[(int)sizeof(T) - 5]>`: `int`
- `vt<T()>`: `int[2]`, `void()`
- `vt<void(T)>`: `void`
- `vt<int T::*>`: `int`
- `vt<CBox<T>>`: `S`
- `vt<IC<T::size>>`: `S`
- `vt<IC<(1, T::s)>>`: `Stat`
- `vt<NT<T, 0>>`: `S`, `void *`
- `vt<__underlying_type(T)>`: `int`
- `vt<__make_unsigned(T)>`: `float`
- `vt<decltype(Tm(dv<T>()))>`: `int`, `S`
- `vt<T __attribute__((vector_size(16)))>`: `S`
- `vt<_BitInt(sizeof(T) - 4)>`: `int`
- `vt<_Atomic(T)>`: `int &`
- `vt<decltype(new T(dv<void *>())), decltype(dv<T>().nope)>`: `int`
- `dv<T &>()[{1}]`: `Sub`, `S`
- `dv<T &>() = {dv<void *>()}`: `int`, `AggI`, `Ref`
- `dv<T>() + dv<void *>()`: `OA`, `OB`
- `dv<T &>()({dv<void *>()})`: `Fi`, `Fa`
- `dv<T &>().m({dv<void *>()})`: `Mi`, `Ma`
- `T::m({dv<void *>()})`: `Mi`, `Ma`
- `T({dv<void *>()})`: `Ci`, `Ca`
- `T{{dv<void *>()}}`: `Ci`, `Ca`, `int`, `AggI`
- `new T({dv<void *>()})`: `Ci`, `Ca`
- `static_cast<T>(dv<void *>())`: `int`, `DC`
- `(T)dv<void *>()`: `DC`, `PC`
- `new T[2]{{dv<void *>()}}`: `int`, `AggI`, `DC`
- `T{1, 2}`: `Ref`
- `T(1, 2)`: `Ref`, `Arr`, `NDagg`
- `T{1}`: `NDagg`
- `new T(1, dv<void *>())`: `AggI`, `Ref`, `Arr`
- `dv<T>() < dv<T>()`: `CB`
- `dv<T>() != dv<T>()`: `EB`
- `[x = T{dv<void *>()}] { }`: `int`, `AggI`
- `dynamic_cast<T>(dv<Poly *>())`: `int *`
- `static_cast<S *>(dv<T *>())`: `int`
- `dv<T &>().size = 1`: `CS`
- `++dv<T &>()`: `const int`, `S`
- `dv<void (*)(int &)>()(dv<T &>().b)`: `Bits`
- `sizeof(int[dv<T>()])`: `int`, `S`
- `dv<T>().begin()`: `S`
