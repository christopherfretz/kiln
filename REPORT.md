# WP-5796: a lambda's requires-clause is not checked inside a function's requires-clause

Step 1: cause, matrix, proposal. No product code. Everything was run on main 391fc8439 at
`-fclang-compat=22` and `=19`, `-std=c++20`, against clang 22 and 19 and g++ 13, 14 and 16.1.
"Prototype" is a throwaway build with the three parts below behind a switch; with the switch off it gives main's
answer on every row.

```cpp
struct N { static constexpr bool v = false; };
template<class T> int d(T *) requires ([](T *p) requires (T::v) { return 1; }((T *)nullptr) == 1) { return 1; }
template<class T> char (&d(...))[9];
static_assert(sizeof(d<N>((N *)nullptr)) == 9);   // main: "4 == 9"; the five others accept
```

## Cause (confirmed by the prototype)

`check_function_constraints` (`crates/kiln_sema/src/templ/concepts/sat.rs:250`) walks the contexts around the function and
returns `None` ("nothing to check") when one is dependent (`sat.rs:264-270`). All callers read `None` as "viable".

A constraint of a function template is substituted from the template's pattern. The lambda rebuilt there has final arguments and
a non-dependent closure type, but the closure's parent context is the pattern, which is dependent. The walk passes the
closure, reaches the pattern and gives up. Clang's `DeclContext::isDependentContext` answers at such a closure and does not look
further out (from knowledge of clang's source, not re-read for this report; the measured answers agree).

The clauses of concepts and of class and variable templates are substituted from the enclosing scope, so they are checked. A generic
lambda is checked by deduction. Wrong are the call operator of a non-generic lambda, and a non-template member of a
local class inside the lambda.

## Matrix

`pub/matrix.tsv` has all 580 rows (290 programs, `X` = satisfied `S` or unsatisfied `N`), with the keys; `pub/rows.txt` has the programs.
4 = the constrained function was chosen, 9 = the fallback.

- 495 rows: main is unchanged by the prototype. 85 rows change at one level or both: 77 unsatisfied, 8 satisfied.
- **Wrong on main, unsatisfied, non-generic lambda with a trailing clause:** trailing clause and template head of a function; member,
  friend and constructor templates; deduction guide; nested and simple requirement; `noexcept` in the clause; abbreviated function; conversion and
  operator templates; address of a function; partial ordering; fold; packs; captures; lambda in a lambda; a clause that calls a concept, a
  function, a requires-expression or another lambda.
- **Wrong in the other direction:** `!requires { [](T *) requires (T::v) {...}(...); }` makes a viable function not viable (`pub/negated.cpp`).
- **Accepts invalid:** explicit instantiation and explicit specialization of the function (`pub/explicit-inst.cpp`).
- **Failure inside the lambda's clause:** `T::nope` is soft in every compiler (9, no error); a clause of type `int`, a non-constant clause and
  an error while instantiating something it names are hard errors in every other compiler. Main accepts all four and chooses 4.
- **Right on main:** generic lambdas (template head, constrained `auto`, trailing clause); lambdas in a concept, in a partial specialization, in a default
  template argument, in `decltype`; a lambda returned from a function and called in the clause; a lambda variable; every control outside a constraint.
- **Clang differs from g++ and main agrees with g++** in partial specializations, alias templates, default template arguments and `decltype` in
  a signature (35 programs, with two local-class and lambda-in-default forms). The proposal does not touch them.

## Keys

No key on main vouches for an unchecked clause. In the 85 rows the key of the outer function has `cert=0`, or there is no key
(one row, `A-local-class`). In 79 of the 85 rows the dump also reports an unaccounted silent name; in 6 it does not, and `cert=0` is the only sign. The one `cert=1` (row `B-ordering`) belongs to the other overload, which has no lambda.
Dumping keys changes no answer.

With the proposal the lambda gets its own keys, one for the call operator and one for the conversion function, both `cert=0`. The outer key stays
`cert=0`, and its unaccounted count rises (2 to 4 in the first row). It still lists the name in the lambda's clause as silent.
**The special case in WP-5686 (`note_silent_lambda_names`) is therefore still needed.** Only the reason in its comment
("called without a check of its own") becomes wrong.

## Proposal: three parts

- **A. The fix.** Stop the walk at a closure whose type is not dependent.
- **C. Parameters of a requires-expression named in the lambda's clause (N1).** `requires(T t) { [](T *) requires (decltype(t)::v) {...}(...); }`
  leaves `t` unmapped, because `record_member_constraints` (`templ/subst/lambda.rs:929`) keeps local mappings only inside an open function. Main already rejects
  this in a concept, with an internal-error text (`pub/n1-concept.cpp`).
- **D. A pack in a qualifier (N2).** `expr_packs` (`templ/pack.rs:1508`) does not look at the qualifier of a dependent `Ts::v`. Main already rejects
  this in a function body (`pub/n2-body.cpp`).

**A alone breaks programs that main accepts**: `pub/n1-fn.cpp` and `pub/n2-fn.cpp` are right today only because the clause is not checked. A must not land before C and D.

| program | main | A | A+C+D | clang 22 / 19 | g++ 14 |
|---|---|---|---|---|---|
| brief.cpp, negated.cpp | rejects | accepts | accepts | accepts | accepts |
| explicit-inst.cpp, nonbool.cpp | accepts | rejects | rejects | rejects | rejects |
| n1-fn.cpp | accepts | **rejects** | accepts | accepts | accepts |
| n1-concept.cpp | rejects | rejects | accepts | accepts | accepts |
| n2-fn.cpp | accepts | **rejects** | accepts | accepts | crashes |
| n2-body.cpp | rejects | rejects | accepts | accepts | crashes |

With A+C+D every row at level 22 has the answer of clang 22 or of g++, and no row right on main becomes wrong.

### Left at level 19

- `B-outer-glam-param`, satisfied (the clause names a parameter of a generic lambda around it): main 4, prototype 9 without an error. Clang 19 gives 9 **with** an
  error, clang 22 and g++ give 4. This is the one valid program found that main accepts and the prototype does not.
- `A-lam-nested-generic-U`, satisfied: main 9 with an error, prototype 9 without, clang 19 gives 4. Wrong before and after.
- `B-capture-pack`, unsatisfied: prototype 9 (as clang 22), clang 19 gives 4.

## Risks

- **Programs that change.** Code with a false or ill-formed clause in this position gets another overload or an error, as in the other compilers.
- **Corpus.** 10574 conformance files, main's answer against A+C+D, at both levels: same exit code and same output, except crash-report tests, whose
  output holds a random file name (5 files at level 22, 6 at level 19). An earlier run printed each skipped clause: only two tests reach the early return,
  both outside a constraint. **So the corpus has no coverage of this defect**, and the equal result says little about the fix.
  This was a plain syntax-only run of each file, not the test runner: directives were not checked, and tests with several units ran without their other units.
- **Library headers.** All standard headers of libc++ and of libstdc++ 16 in one unit, C++23, both levels: no skipped clause, no error.
- **Cost.** 1000 specializations of the first program: 398 M instructions on main, 470 M with A, 505 M with A+C+D, about 0.1 M per checked call.
  Without a clause on the lambda there is no measurable change (392 M in each).
- **Format numbers.** None expected: A and D add no stored state. The prototype of C reuses a list that is not stored. If the final form of C needs a new field in the
  snapshotted state, it needs a PCH format number. A PCH or module written by an older build keeps its old answer.
- **C needs design work.** The prototype never removes entries recorded outside a satisfaction check, and it bypasses the atom cache for these lambdas.

## Not checked

PCH and module round trips; the written-refs goldens, census and sweeps; the unit tests; code generation; clang's source; aarch64.
Library code outside the standard headers was not tried.

## Side finding

`tests/conformance/ext.gnu.compound.literal/namespace-scope-diagnostics.cpp` ends in an internal compiler error on main at level 19. The test requires clang 22, so no lane shows it.
