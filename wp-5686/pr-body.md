WP-5686: a completeness account for constrained lambdas and the implicit `operator==`

**Based on WP-5685's branch (head `@@BASE@@`, merged here), which is based on WP-5645's; lands after both.** "Before" below is always WP-5685's code, so the numbers are this change alone.

## What was wrong

With `-fkiln-written-ref-keys`, three kinds of function with a constraint of their own had satisfaction keys without an account (`unaccounted=? cert=0`):

```cpp
struct Y { static constexpr bool v = true; };
template<class T> int w(T t) { return [](T) requires (T::v) { return 7; }(t); }
int a = w(Y());                                          // operator() of the lambda
template<class T> int q(T) { int (*p)(T) = [](T) requires (T::v) { return 7; }; return 0; }
int b = q(Y());                                          // its conversion function
template<class T> struct E { auto operator<=>(const E &) const requires (T::v) = default; };
bool c = E<Y>() == E<Y>();                               // operator== declared implicitly
```

The bindings were there; no constraint region said whether they were all of them.

## What changes

- The call operator of a non-generic lambda owns the span of its trailing requires-clause, like every other function. The key of a lambda rebuilt in an instantiation uses the region of its written lambda; that also gives generic lambdas in templates and in other generic lambdas their account.
- A lambda's conversion function has the constraints of the call operator ([expr.prim.lambda.closure]/9) and repeats its `Constraint` spans.
- The `operator==` declared for a defaulted `operator<=>` has that function's trailing requires-clause ([class.compare.default]/5) and repeats its span.
- As for WP-5685's guides: if a source has a constraint but no span, the copy gets none and the key keeps `?`. The repeated spans make no `Deduction` region and no part in the selection coverage.
- Compilation without `-fkiln-written-ref-keys` does nothing new. The PCH and module formats are unchanged (`format_record` passes without a step).

**Excluded: a closure that belongs to a template itself.** Its number in the key counts the substitutions into that template before it: `al::(lambda #2)` in one unit is `al::(lambda #5)` in another. An account there would be one of a name that does not hold still, so these keys keep `unaccounted=? cert=0` until the names are fixed (WP-5677). The places:

- an alias template; a default template argument of a function or class template;
- a requires-clause (of a function, class, alias, guide or partial specialization) and the body of a concept;
- the type of a variable template;
- what an implicit guide or a conditional `explicit` takes from a class;
- a function's signature that no specialization has claimed yet.

A closure in a body, an initializer, a default function argument, a `noexcept`, a base clause or a variable template's initializer belongs to the specialization, has one name whatever was used before, and gets its account. A test runs each place with the key's use alone and after three other uses: an excluded one must read `?` and must change its name (so the test fails, and the exclusion can go, when the names are fixed), an included one must have equal keys with `unaccounted=0 cert=1`.

The rule follows the closure's owner, so some places with a stable name stay `?` too: return and parameter types, member aliases, enumerators, the target types of guides, the types of conversion operators.

**Side effect of the exclusion.** No key that had a number loses it. Seven keys of the corpus stay `?`, as on main: 4 in the concept `L5` of `temp.constr.atomic/p1-used-parameter-mapping-lambda.cpp`, 2 in the concept `K4` of `p3-generic-lambda-forms.cpp`, 1 in `temp.friend/hidden-friend-requires-sizeof-enclosing-run.cpp`.

## The standard library

The headers of WP-5685's table, each alone, one unit with 65 standard headers, and the program that uses 17 of them (libstdc++ 13.3 and 14.2, C++23 and C++26, levels 22 and 19, x86_64): no key changes, is lost or is new. None of them read `unaccounted=?` before this change, and none does now. This change is for lambdas and comparisons in a user's own code.

## The conformance corpus

WP-5685's code against this change, 10787 files, x86_64, each in the mode of its `//@ std:` line, else C++26; both builds with the same profile. The numbers of changed keys are the same at both levels:

| | levels 22 and 19 |
|---|---|
| keys compared | 380094; 481525 |
| satisfaction keys from `?` to a number | 270 |
| ... `unaccounted=0 cert=1` (of these `unsatisfied`) | 238 (88) |
| ... `unaccounted>0 cert=0` (of these `unsatisfied`) | 32 (15) |
| keys that are gone (below) | 4 |
| **from a number to `?`, from `cert=1` to `cert=0`, a `rows=` that falls, new keys** | **0** |
| **exit code differs** | **0** |
| selection-coverage points from incomplete to complete | 10 |
| ... from complete to incomplete (below) | 8 |

- Eight numbered keys that read one of these keys count one less.
- Satisfaction keys that still read `?`: 12. Seven are the excluded closures above; five are guides of an alias template (`p3-alias-guide-constraints.cpp`, WP-5650).

**Keys that are gone.** WP-5645's rule: no satisfaction key when substitution into the constraint performs no lookup. All four had `rows=0` and `unaccounted=?`:

| Key of | clause | at |
|---|---|---|
| conversion function of a lambda, `<int>` | `sizeof(u) > 0` | `conversion-generic-requires-param-run.cpp:22` |
| conversion function of a lambda, `<int>` | `sizeof(u) == sizeof(U*)` | `conversion-generic-requires-param-run.cpp:24` |
| implicit `operator==` of `A<int>` | `sizeof(T) > 100` | `implicit-eq-template.cpp:30` |
| implicit friend `operator==` of `C<int>` | `sizeof(T) > 100` | `implicit-eq-template.cpp:35` |

**Coverage points that are no longer complete.** A selection-coverage point in a constraint is complete only if the keys that carry its rows have an account of 0. In the clauses of four lambdas the key had no account, and the points read complete; now the key has one with `unaccounted=1`, and they read `incomplete(key-account)`. All eight, the same at levels 22 and 19:

| Points | main | WP-5685 | this change | what the key counts | control |
|---|---|---|---|---|---|
| `expr.prim.lambda/requires-enclosing-local.cpp` 49:44, 49:57 | complete | complete | incomplete (key-account) | the name `HE` (49:54), an enumerator whose value was known | 1 |
| `expr.prim.lambda.capture/init-capture-requires-clause-odr-used.cpp` 15:72, 15:74 | incomplete (uncovered) | complete | incomplete (key-account) | no name: one charge (`unaccounted-misses=1`) for the call of `add`, whose return type is deduced from a fold | 2 |
| `expr.prim.lambda.capture/init-capture-pack-requires-clause.cpp` 8:72, 8:74 | incomplete (uncovered) | complete | incomplete (key-account) | the same | 2 |
| `expr.prim.req.general/p5-generic-lambda-requirement-order.cpp` 58:61, 58:82 | incomplete (uncovered) | complete | incomplete (key-account) | the name `type` (58:82), after the requirement that failed | 3 |

Only the first two are complete on main. They reduce to this program, whose two points (4:39, 4:52) and key change in the same way; the missing row for `H::HE` is WP-5744, and a test pins the points until then:

```cpp
template<int N> void f() {
  enum { E = N };
  struct H { enum { HE = N }; };
  auto l = []<class T>(T) requires (E > 0 && H::HE > 0) {};
  l(1);
}
template void f<3>();
```

The controls are member templates with a clause of that shape. Each has `unaccounted=1 cert=0` and reads `incomplete(key-account)` at every point of its clause, the same on main, on WP-5685 and with this change:

```cpp
// 1: counts the enumerator `E`
template<int N> struct F {
  enum { E = N }; struct H { enum { HE = N }; };
  struct L { template<class T> void op(T) const requires (E > 0 && H::HE > 0) {} };
  void g() { L().op(1); }
};
template struct F<3>;
// 2: one miss; none if `Add` returns 0
struct Add { template<class... V> auto operator()(V... v) const { return (v + ... + 0); } };
struct I { int operator()(int x) const { return x; } };
template<class F, class... S> struct X {
  template<class T> static int op(T a) requires requires { F()(S()(a)...); } { return 1; }
};
int e = X<Add, I>::op(1);
// 3: counts the second `type`
template<class T> struct S;
template<class T> struct R {
  template<class U> int op(U) const requires(!requires { typename U::type; typename S<T>::type; }) { return 0; }
};
int b = R<int>().op(0);
```

**Coverage points that become complete.** Ten, the same at both levels, and none of them complete on main or on WP-5685: `expr.prim.lambda.capture/init-capture-in-requires-clause-siblings.cpp` 10:44, 13:54, 16:62, 19:65, 22:56, 43:71; `expr.prim.lambda.capture/init-capture-in-requires-clause.cpp` 8:46; `expr.prim.lambda.capture/init-capture-requires-clause-odr-used-run.cpp` 32:51; `temp.constr.atomic/p3-nested-generic-lambda-levels.cpp` 11:70, 12:55. These 18 points are every coverage change of this package over the corpus.

## Not changed

- **WP-5677**: the numbers of closures. A key that has such a closure as an *argument* (`sat:f<al::(lambda #2)>`) reads `cert=1` on main when the constraint is accounted, although its name counts substitutions; this change does not touch that.
- **WP-5650**: the guide of an alias template or of an inherited constructor, and an explicit specialization of a member template, keep `?`. The spec lists them beside the excluded closures.
- **WP-5692, WP-5691, WP-5676**: as in WP-5685.
- **WP-5613, WP-5666**: programs with a lambda in a constraint that stop kiln on main. Each gives the same exit code as on main with keys alone, with the dump alone and with both.

## Tests

`crates/kiln_driver/tests/constraint_accounts.rs`, most forms beside a written control with the same clause:

- lambdas in templates, not generic, with a capture, generic, and unsatisfied, beside a class with that `operator()` (`lambdas_in_templates_account_as_members`);
- conversion functions of both kinds of lambda (`conversion_functions_of_lambdas_account_the_call_operators_constraints`);
- the implicit `operator==` of a member and a friend `<=>`, in a local class, in a member template, and unsatisfied, beside a written `operator==` (`implicit_equality_accounts_the_clause_of_the_three_way_comparison`);
- 13 places where a closure's number counts substitutions: no account, and the name does change (`a_closure_whose_ordinal_counts_substitutions_has_no_account`);
- 10 places where it does not: equal keys, `unaccounted=0 cert=1` (`a_closure_of_a_specialization_is_accounted`);
- a header read as text, from a PCH and from both kinds of module (`lambdas_and_equality_account_over_a_pch_and_a_module`);
- the two coverage points that WP-5744 turns, reduced and in the corpus file (`a_local_classes_enumerator_leaves_a_lambdas_clause_incomplete`).

@@MUT@@

## Validation

@@VAL@@

## Not run

- The host is x86_64: CI's aarch64 lanes are not covered, and neither are the goldens and per-test keys-sweep ceilings that exist for aarch64 only. No conformance test is new.
- The full `cargo xtask ci` as one command.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
