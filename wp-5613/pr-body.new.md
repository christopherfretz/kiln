WP-5613: written-reference tables of a partial's arguments and of failed signatures

With the tooling records on, kiln stopped on valid code. The three reported programs and their neighbours:

| program | options | on main |
|---|---|---|
| a lambda whose key name leads back to itself (in a partial or explicit specialization's arguments, in a template parameter's type or default argument) | keys and dump | stack overflow |
| `__builtin_offsetof(T, a)` in a partial's argument | dump | internal check failed: "dependent entry inside template argument list lies outside recorded arg-list span" |
| `^^T::size` in a partial's argument | keys and dump | internal check failed: "partial N has complete keys and a match miss" |
| a destructor name that fails in a requirement, in a function template's signature | keys and dump | internal check failed: "failed deduction attempt of 'f' buffered evidence but committed no key ..." |
| the same name where an alias template, a default template argument or a template parameter's type completes past it | keys and dump | internal check failed: "completed substitution of alias 'al' has no Alias key" (or "... of a default argument of 'A' has no DefaultArg key") |

"keys" is `-fkiln-written-ref-keys`, "dump" is `-fkiln-dump-written-refs`. All fail at levels 22 and 19, and none with the records off.

## Causes and fixes

**1. The overflow was a cycle, not deep recursion.** A closure's scope is the declaration it is written in, so what a scope prints (template arguments, a parameter's type, a signature) can hold a closure whose scope is that component again. A function mentioned in its own signature already printed a marker. That is now the rule for every scope a key prints (`AstNames::write_key_scope`): a declaration whose component is being printed is on the chain, and its inner mention is a marker: `(enclosing function)`, `(enclosing parameter)`, or the name with `<(enclosing arguments)>`. A name reaches an enclosing declaration only through that function, so there is no per-form case.

```cpp
template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct has_size { static constexpr bool v = false; };
template <class T> struct has_size<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> { static constexpr bool v = true; };
int main() { return has_size<int>::v; }
```

**2. The offsetof record was wrong; the check was right.** The check that a partial is more specialized than its primary template substitutes the arguments with no instantiation open, so the member name was recorded a second time, after its argument list was closed. The substitution now calls `rebuild_builtin_offsetof`, which records nothing. Only the parse records a designator.

**3. A name without a table entry cost the whole key.** `size` in `^^T::size`, and `~nope` in a requirement, have no entry that could hold the failed lookup. The attempt was marked and its key dropped, so the unit's other keys claimed to be complete, or a key was missing where the end-of-unit check needs one. Now:

- a rejected partial match, and a failed or rejected deduction, commit their key with one miss (`failed cert=0`);
- an alias, a default template argument and a template parameter's type that complete past such a name commit their key with the miss counted. These are the kinds, beside satisfaction (which counted it already), whose completion the end-of-unit check requires a key for;
- a key counts one miss for all the reflected names it resolved, and none when it has another miss: the value of an expression that reads the name is one already;
- a match or deduction that completes past such a requirement commits no key, as before.

**4. Equal failed calls share one key.** A deduction that fails on a signature substitutes it again at the next call, with new closures. The two attempts had keys with one name and different contents behind it, which is the internal check "distinct substitution keys share the header". A closure's identity in a key is now the function template, the canonical arguments of the attempt, the lambda-expression and which of the closures the signature makes from it. No number counts attempts. A unit that calls `f` once and one that calls it three times have the same key, also when the calls are on both sides of a PCH or an import.

- The first attempt's content stays. A later one with another outcome or content marks the key `diverged` (spec/ast.md §18.14.12), as for a signature without a closure: a class completed between two calls, or a function that argument-dependent lookup finds only at the second one.
- A debug assertion holds that a repeat which is not marked has the rows, the delegations and the misses of the first.

No check was relaxed. The public name `kiln_ast::dump::AstNames::subst_function_frame` is now `subst_name_frame` (type `SubstNameFrame`, was `SubstFunctionFrame`).

## Older PCH and module files

The layout of a PCH and of a module image does not change (the snapshot format and the image version stay), but what an older PCH says does matter. Two builds that record no commit can read each other's PCH. With one written by main, this branch gave wrong answers in three ways:

1. with keys, `partial:P<S, void>` of the example below was `cert=1`, where the header read as text gives `cert=0`;
2. with and without keys, the `spec-miss` lines of names in reflect-expressions were missing;
3. with keys, valid code stopped with rc=1 on an internal check, for an alias template, a function template or a partial specialization whose attempt main leaves without a key ("completed substitution of alias 'al' has no Alias key", "spurious SpecMiss for 'f' remains at occurrence already covered").

The PCH's identity has a new component for this, `written-reference misses` = `1` (spec/pch.md). It is there in every recording mode, because of the second case. A PCH without it is replayed from its header, which closes all three. Checked with 7 programs at levels 22 and 19, with the dump alone and with keys, and PCHs written by main 15068a2d8 and main 301d44dbb: before the change all 56 were restored; now all 56 are replayed ("written-reference misses differ"), with rc=0 and the table of the header read as text. This branch's own PCHs are still restored (28 of 28), with the same table.

- **A module file without an image** is replayed from its source, and the table is the textual one whichever build wrote it (the same programs).
- **A module image needs no step.** kiln writes no image for a unit with one of the constructs whose rows or keys change, so no older image can hold such a row. Checked with 11 constructs: none of 264 writes with the use in the same module got an image ("a reflection or splice", "a requires-expression in a type", "a lambda expression in a type", "an expression (annotation) the image does not carry"), at levels 22 and 19, and none with the template in another module. A grid of requirement forms used as values gave 156 units with an image written by main; each reads like a replay of the module, but main and this branch print the same for them, so they do not exercise the change. That grid ran at level 22 only, and all of this on x86_64 only.

## Changed answers

No compile verdict, diagnostic or IR changes: with the records off, a selection of 1157 conformance tests was compiled to IR on main and here, at levels 22 and 19 and for x86_64 and aarch64 (4628 comparisons of IR, diagnostics and exit code). All are equal but the four of `ice-parse.cpp`, whose crash report prints random file names and the commit. 2476 of the equal ones stop with the same error on both, many because the test needs an option the comparison did not give.

Compared against main 15068a2d8: every conformance test of main (10489 files) with its own arguments (C++26 where it names no standard), at levels 22 and 19, with the dump alone and with keys and dump: exit code, table and diagnostics of 41956 pairs of runs, none without a result. The branch's side is the build of 79583a38b; the two later commits change only the PCH identity check, tests and texts. 224 pairs differ:

- 72, in 18 tests, only by new `spec-miss` lines (point 1 below). Seven of the 18 need a GCC toolchain directory in their arguments; a comparison that does not fill it in finds only the other 11. No key line is added, removed or changed.
- 126, in 32 tests, only by the path of the compiler's own headers in a diagnostic.
- 26, in 7 tests, only by the commit and the random file name in a crash report that main prints too. Five of these tests ask for the crash (`driver.crash`). The other two crash in constant evaluation on main as well: `expr.cond/unreachable-code-complex-omitted-operand`, which is marked `xfail`, and `ext.gnu.compound.literal/namespace-scope-diagnostics` at level 19, where the test runner skips it (WP-5743).

**1. New `spec-miss` lines: main dropped a name without saying so.** The table gains these lines, each at a name in the operand of `^^` that depends on a template parameter, and loses none (lines per dump, the same at both levels, with and without keys):

- `dcl.attr.annotation`: `lambda-call-operator` 2
- `expr.reflect`: `computed-scope-special-names` 5, `dependent-qualified-names` 8, `destructor-names` 3, `member-access` 1, `operator-function-names` 3, `operator-template-ids-kiln` 2, `operator-template-ids` 1, `p5-qualified-names` 1, `pack-index-scope` 1, `template-id-signature-collide-run` 2, `template-id-signature-distinct-run` 2, `template-id-signature-mangle-divergent-run` 7, `template-id-signature-mangle-kiln-run` 7, `template-id-signature-mangle-run` 7, `template-keyword-dependent-reflection-name` 1
- `temp.constr.atomic`: `p2-dependent-reflection-identity` 2, `p2-dependent-reflection-identity-neg` 2

```cpp
struct S { int size; };
template <class T> consteval bool whole() { return ^^T::size == ^^S::size; }
template <class T> consteval int twin(T t) { return t.size; }
static_assert(whole<S>() && twin(S{3}) == 3);
```

For `t.size` the table has a dependent entry and `S::size spec=twin<S>`. For `^^T::size` main has the entry of `T` and nothing for `size`, so nothing told a reader that the table is incomplete there. Each specialization that resolves such a name now has one `spec-miss` line at it, which is what spec/ast.md §18.9.4 "Misses" asks of a recording site that cannot record. The line does not depend on the keys. A key counts one miss for all the reflected names it resolved, and none if it has another miss.

**2. A match that completes past such a name goes from `cert=1` to `cert=0`** (§18.9.4 "Misses", §18.14.3). Main's `cert=1` was wrong: its table claims the key is complete and has no entry that says what `size` named. No existing conformance test has such a match: no key line changes in any of them.

```cpp
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
static_assert(P<S>::v == 1);   // main: partial:P@2:27<S, void> rows=0 unaccounted=0 cert=1; now: rows=0 unaccounted=1 cert=0
```

**3. Keys that did not exist,** where main stopped: failed keys for the attempts of cause 3, and alias, default-argument and parameter-type keys with their miss counted.

**4. A shared key can be `diverged cert=0`.** When a class is completed, or a function becomes visible, between two calls with equal arguments, the second attempt differs from the first. Main has two keys of one name there, or stops. The twin of `f` without a lambda prints the same line on main.

## Not fixed here

All of these are on main too.

- **WP-5696: an attempt that makes a closure commits no key for the function itself.** With `f` failing on a name in its lambda, a unit that calls `f(S{})` once has no key for `f`, and one that calls it twice or three times has one with `rows=0 unaccounted=1 failed cert=0`: the repeat is answered from the memoized failure, makes no closure and so may commit. The closure's own key, which has the rows, is there in all three. The remedy is to let such an attempt commit its key, and that adds a key to every failed signature with a lambda in existing input, so it is a change of its own. `the_key_of_an_attempt_that_makes_a_closure` pins today's answers for one, two and three calls.
- **WP-5698: a lambda that fails in the head of a template template parameter**, in a function called with two argument types. Main reports the check "selection attempt link ... rejected by sink" and then overflows the stack. The overflow is gone and the check failure remains.
- **WP-5666: "instantiation(s) or cache fill(s) with recording suspended"** for an alias of a lambda with a default argument, an aligned parameter or a local class, and for a constrained lambda in a function parameter's type.
- **WP-5697: "atomic constraint ... is still value-dependent after substitution"** for a constrained lambda inside another lambda's `noexcept` or parameter type. It needs no option.
- **WP-5677:** closures of alias templates and of default arguments are numbered in the order they are made, so their names in two units can differ.
- **WP-5700:** at level 19 the call of a lambda whose return type holds a third lambda gets the type `void`. One program of `a_closure_in_any_part_of_a_declaration_has_a_finite_name` was reworded because of it; the test says so.

One sweep guard has no program that shows it: `miss_attempt_key` skips a pack-probing sweep. A sweep that finds a pack is rolled back with its misses, and the element substituted next reaches the same name. The code says why it stays.

## Tests

- `written_refs_partial_args` (12 tests) compares each table as text, restored from a PCH, and imported from a module. They cover the reported programs, a lambda in each part of a declaration, equal failed calls (one, two and three, and on both sides of a PCH and a module), calls with other arguments, a signature formed inside another one, a shared key that is and is not diverged, and the pins of WP-5696.
- `pch_snapshot`, `old_written_reference_misses_replay`: a PCH without the new identity component, or with another value, is replayed, with keys and without.
- `tests/conformance/written_refs`: `partial-arg-closure-key-name`, `partial-arg-offsetof`, `partial-arg-reflect-name`, `partial-arg-requires-unrowed-name`, `deduction-requires-unrowed-name`, `completed-unrowed-name`, `reflect-name-counts-once`, `failed-deduction-shared-key`. Each of the eight fails on main 15068a2d8 and on main 301d44dbb, at levels 22 and 19.
- Each clause was turned off in turn, and a test fails for each: the marker for a template parameter or another scope (`partial-arg-closure-key-name`), the shared identity and the closure still owned by its pattern (`failed-deduction-shared-key`), the closure in a parameter's attribute (the same test, and the driver test), the committed key of a completed alias, default argument or parameter type (`completed-unrowed-name`), one miss for all reflected names (`reflect-name-counts-once`), the committed key of a rejected match (`partial-arg-requires-unrowed-name`), the place and the owner of a reflected name's miss (`partial-arg-reflect-name`), and a memoized failure that is poisoned again (`a_failed_poisoned_deduction_commits_a_miss`). The specialization and function-parameter arms of the scope rule show nothing one at a time, because another arm on the same cycle stops it; with the whole rule off, 3 of 5 and 23 of 45 generated programs overflow.
- Generated programs, each at levels 22 and 19 with four settings (dump, keys, both, both with the table verification) against main, run on the build of 79583a38b:
  - 1512 programs, a failing or completing name in 28 places of a declaration, used once, twice and three times (12096 runs), and 504 with a use for another argument between two equal ones (4032 runs): no crash, no failed check, and main's verdict wherever main passes.
  - 45 programs with a lambda in one part of a declaration and 1170 over the arms of the name printer (9720 runs): 114 runs still fail, and main fails or overflows on each of them. These are WP-5666, WP-5697 and WP-5698.

Four existing unit tests of `kiln_sema` change, because a poisoned alias, default argument or parameter type that completes now commits a key:

- `all_unkeyed_kinds_stay_within_spec_unkeyed_mask_on_close_and_repeat` used a poisoned default argument as its example of a scope that commits no key. It now uses one without a root, which still commits none. `a_failed_or_poisoned_dependent_child_keeps_its_parent_edge` and `completed_poisoned_key_marks_its_ordinary_twin` change in the same way and are renamed (`a_dependent_child_without_a_key_keeps_its_parent_edge`, `completed_key_without_a_root_marks_its_ordinary_twin`).
- `a_failed_close_drops_the_rows` closed a poisoned alias as completed. It now closes it as failed, which still drops the rows.

The new `a_completed_poisoned_key_counts_a_miss` holds the changed answer.

## Census

The baseline of the `conformance` suite was recorded again with `census --verify --update`. Main's own 567 tests give the same table on main and on this branch, so every cell that rises does so because of the new tests:

Short names: closure, offsetof, reflect and requires are the four `partial-arg-*` tests; deduction, completed, once and shared are `deduction-requires-unrowed-name`, `completed-unrowed-name`, `reflect-name-counts-once` and `failed-deduction-shared-key`. "main" is main's own tests.

| cell | main | now | from | reason |
|---|---|---|---|---|
| alias: miss | 1161 | 1162 | completed 1 | the alias `al` completes past `~nope`; its key counts the miss |
| alias: silent, role operator, role type | 0 | 2 | completed 2 | `->` and `nope` of the destructor name that fails have no row, beside its miss |
| default: miss | 175 | 176 | completed 1 | the default argument of `def` completes past `~nope`; its key counts the miss |
| default: silent, role operator, role type | 1 | 3 | completed 2 | `->` and `nope` of the destructor name that fails have no row, beside its miss |
| nttp-type: miss | 25 | 26 | completed 1 | the type of `par`'s parameter completes past `~nope`; its key counts the miss |
| nttp-type: nttp-type, role operator, role type | 0 | 2 | completed 2 | `->` and `nope` of the destructor name that fails have no row, beside its miss |
| deduce: miss | 74 | 79 | reflect 1, deduction 2, shared 2 | failed calls whose last name has no entry (`~nope` 4, `^^T::nope` 1) |
| deduce: reach-short, role expr | 5 | 6 | reflect 1 | `any` in the fold of `pack`: the attempt ends at `^^T::nope` before the call is complete |
| partial: miss | 154 | 162 | reflect 7, requires 1 | matches that resolve `^^T::size` or fail on it (7), and one rejected on `~nope` |
| partial: silent | 48 | 53 | closure 2, offsetof 3 | `p->size` in the lambda of `out<S>::in` (2) and the offsetof designators `a`, `b`, `d` (3) have no row under the key |
| partial: role designator | 0 | 3 | offsetof 3 | those designators: only the parse records them |
| partial: role member | 1 | 3 | closure 2 | that `p->size` |
| partial: not reached after a failure | 25 | 27 | requires 2 | the tokens behind the name that fails the requirement |
| sat: miss | 227 | 229 | once 2 | two constraints that reflect a name |
| extent-drops: none, by-decl ns | 1891 | 1935 | closure 4, offsetof 3, reflect 14, requires 4, deduction 3, once 6, completed 7, shared 3 | events of declarations at namespace scope (the `static_assert`s), where no key or pattern holds them |
| unrecorded-selection | 513 | 531 | closure 7, offsetof 2, reflect 7, requires 1, completed 1 | keys whose places are only names that select no function (`P<S>::v`); the sum of the new lines in `keys-sweep-per-test.txt` |
| spec-misses, frame discarded-no-key | 12 | 29 | closure 8, reflect 2, shared 7 | names in a failed or discarded attempt that has no key of its own (WP-5696) |
| spec-misses, frame instantiation | 3 | 10 | once 7 | a specialization that resolves `^^T::size` |

`crates/kiln_driver/tests/front_end_cut_rows.digests` was re-taken: `SubstTable` has one new field, `attempts`, empty on the four units of that test, which adds 160 bytes to the debug text in `refs.lines` of each. No other digest moves. Another package adds a table with +22 bytes to the same four lines, so the file is re-taken in the landing merge of the later one.

`bench/entry-cost/Inputs/digests.txt`: @@DIGEST@@

## Cost

Instructions of a unit with all libstdc++ headers (C++23, median of three runs): 10590.5 M on main and 10591.0 M here with the records off (+0.004 %); 15172.7 M and 15190.4 M (+0.12 %) with keys.

## Validation

x86_64 only; nothing ran on aarch64 or macOS hardware, and the `[aarch64]` sweep ceilings of the new tests were measured on x86_64.

Two builds were used. The head is 8253d7cdd. 79583a38b is the last commit that changes compiler code outside the PCH identity check; the two commits after it change that check, tests and texts. Only what the first list names ran on the head.

On the head:

@@GATES@@

On the build of 79583a38b, not repeated on the head for that reason:

- the keys sweep of the conformance suite (level 22, libc++ 19 headers, GCC 16.1): 9814 passed, 0 failed, 683 skipped;
- the comparisons with main (dumps of the corpus, IR and diagnostics with the records off), the generated programs, the images of the module section and the figures under Cost.

The tests of the workspace packages not named above ran in the land run only.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
