# WP-5802 step 1: where a failure in constraint normalization reaches somebody else's SFINAE context

Base: main 391fc8439, no fix. Compilers: clang 22.1.8, clang 19.1.7, g++ 13, g++ 14.2.0, g++ 16.1. C++20 unless said. "kiln 22 / 19" is
`-fclang-compat=22` / `=19`. A cell is the program's exit value; `rej` = rejected. In the programs built on `p<Y>(0)`, 1 is the
right answer of an accepting compiler and **2 is the leak**: `p(int)` was silently removed.
Each program exists in two variants with different atoms: in U the atom does not name the failed concept parameter
(`concept Any = true`), in N it does (`sizeof(X*) > 0`). One value in a cell means that both variants agree.

## Result

1. **The leak is everywhere a constraint is normalized**, not only in function template ordering: members, constructors, conversion functions,
   operators, address of an overloaded function, guides, class and variable partial specializations, constrained default constructors, a requires-expression, and
   (level 22 only) template template arguments. Where no deduction encloses the comparison the same error is
   printed instead, so at level 19 kiln rejects programs clang 19 accepts (`direct`, `partial-primary`, `destructor`, `explicit-spec`, `explicit-inst`).
   Redeclaration matching does not normalize: no leak.
2. **One program gives two answers for one expression.** The normal form is cached although it failed, so only the first use fails:
   `p<Y>(0) * 10 + p<Y>(0)` returns 21 at both levels. An earlier use in a header, through a PCH or in an imported module, turns `p<Y>(0)` from 2 into 1.
3. **VALID code is hit: `fold` in C++26 returns 2 at both levels; clang 22, clang 19, g++ 14 and g++ 16.1 all return 1.**
   `template<class... X> concept All = (Any<typename X::x> && ...);` with `requires (All<Z, Z> || V<T>)`. A hard error at level 22 would be wrong here. Kiln expands a
   fold in C++26 and then substitutes each element; the fix must keep a failure inside a fold a plain "not satisfied" atom.

## Two points where the brief's ruling does not match the compilers

**Level 19 is not always "accept".** Measured: with one side unconstrained clang 19 accepts (Table 1, except the template template and alias-guide rows). With both sides constrained (Table 2)
it accepts when the atom does not name the failed parameter (U) and gives a HARD ERROR when it does (N; `b-guide` accepts both). This fits a
normal form that is built only if both sides are constrained and that substitutes only the parameters an atom names (inferred from the table, clang's source not read).

**Level 22: clang's error does not come from the ordering.** Clang 22 and the three g++ also reject with a single candidate (`fn-template-one`), when another candidate wins by its
conversions (`earlier-wins`), and when the other operand of `||` is already true (`short-or`). The note is `while checking constraint satisfaction for template 'q<Y>'`: the error is due as soon as the constraints are
CHECKED. So the brief's reverse test ("an earlier candidate wins without ordering: no error at any level") is wrong for `earlier-wins`. The programs without an error in
every compiler are those where the constraints are never checked (`arity`, `deduction-fails`, `nontemplate-wins`, `unused`), where the failing argument depends on an enclosing template's parameter
(`member-fn-template`, `member-class-partial`, `member-partial-primary`: `Nx<O, T>` with `O` = `Z`) or on the template's own (`concept-dep`), and where the concept-id is inside an atom (`neg`).

Main accepts those single-candidate programs at level 22 with value 1. That is accepting an ill-formed program (no diagnostic required), not a wrong value.
## Table 1: every place that normalizes, one side unconstrained

| program | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| two function templates (the brief's program) (`fn-template`) | 2 | 2 | rej | 1 | rej | rej | rej |
| the same, `V<T> \|\| Nx<Z, T>` (`fn-template-and`) | 2 | 2 | rej | 1 | rej | rej | rej |
| the same through a concept `Outer` (`in-concept`) | 2 | 2 | rej | 1 | rej | rej | rej |
| members of a class template specialization (`member`) | 2 | 2 | rej | 1 | rej | rej | rej |
| the same, a perfect match beside a template (`member-perfect`) | 2 | 2 | rej | 1 | rej | rej | rej |
| constructors (`ctor`) | 2 | 2 | rej | 1 | rej | rej | rej |
| conversion functions (`conversion`) | 2 | 2 | rej | 1 | rej | rej | rej |
| overloaded operators (`operator`) | 2 | 2 | rej | 1 | rej | rej | rej |
| address of an overloaded function template (`addr-template`) | 2 | 2 | rej | 1 | rej | rej | rej |
| address of an overloaded member (`addr-member`) | 2 | 2 | rej | 2 | rej | rej | rej |
| a guide against the implicit guide (`guide`) | 2 | 2 | rej | 1 | rej | rej | rej |
| two written guides (`guide-guide`) | 2 | 2 | rej | 1 | rej | rej | rej |
| guides through an alias template (`guide-alias`) | 2 | 2 | rej | 1 (N: rej) | rej | rej | rej |
| class template partial specializations (`class-partial`) | 2 | 2 | rej | 1 | rej | rej | rej |
| variable template partial specializations (`var-partial`) | 2 | 2 | rej | 1 | rej | rej | rej |
| partial specialization against its primary (`partial-primary`) | rej | rej | rej | 1 | rej | rej | rej |
| template template argument, in a deduction (`ttp-fn`) | 2 | 1 | rej | 1 (N: rej) | rej | rej | rej |
| template template argument, plain template-id (`ttp-both`) | rej | 1 | rej | 1 (N: rej) | rej | rej | rej |
| template template argument more constrained (`ttp-arg`) | rej | 1 | rej | rej | rej | rej | rej |
| constrained default constructors (`default-ctor`) | 2 | 2 | rej | 1 | rej | rej | rej |
| constrained copy constructors (`__is_trivially_copyable`) (`copy-ctor`) | 1 | 1 | rej | 1 | rej | rej | rej |
| constrained destructors (`destructor`) | rej | rej | rej | 1 | rej | rej | rej |
| `requires { q(u, 1); }` (`nested-req`) | 2 | 2 | rej | 1 | rej | rej | rej |
| redeclaration of a constrained template (`redecl`) | 1 | 1 | rej | 1 | rej | rej | rej |
| redeclaration by a friend (`friend`) | 1 | 1 | rej | 1 | rej | rej | rej |
| the call outside any template (`direct`) | rej | rej | rej | 3 | rej | rej | rej |
| explicit specialization of a member (`explicit-spec`) | rej | rej | rej | 1 | rej | rej | rej |
| explicit instantiation of a member (`explicit-inst`) | rej | rej | rej | 1 | rej | rej | rej |

## Table 2: both sides constrained

| program | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| `b-fn` | 2 | 2 | rej | 1 (N: rej) | rej | rej | rej |
| `b-member` | 2 | 2 | rej | 1 (N: rej) | rej | rej | rej |
| `b-class-partial` | 2 | 2 | rej | 1 (N: rej) | rej | rej | rej |
| `b-var-partial` | 2 | 2 | rej | 1 (N: rej) | rej | rej | rej |
| `b-guide` | 2 | 2 | rej | 1 | rej | rej | rej |
| `b-addr` | 2 | 2 | rej | 1 (N: rej) | rej | rej | rej |
| `b-default-ctor` | rej | rej | rej | 1 (N: rej) | rej | rej | rej |
| `b-partial-primary` | rej | rej | rej | 1 (N: rej) | rej | rej | rej |
| `b-ttp-fn` | 2 | 1 | rej | 1 (N: rej) | rej | rej | rej |
| `b-ttp-fn2` | 2 | 1 | rej | 1 (N: rej) | rej | rej | rej |

## Table 3: when is the error due at all

| program | kiln 22 | kiln 19 | clang 22 | clang 19 | g++ 13 | g++ 14 | g++ 16.1 |
|---|---|---|---|---|---|---|---|
| `fn-template-one` | 1 | 1 | rej | 1 | rej | rej | rej |
| `member-one` | 1 | 1 | rej | 1 | rej | rej | rej |
| `earlier-wins` | 1 | 1 | rej | 1 | rej | rej | rej |
| `b-later-decides` | 1 | 1 | rej | 1 | rej | rej | rej |
| `short-or` | 1 | 1 | rej | 1 | rej | rej | rej |
| `short-and` | 1 | 1 | rej | 1 | rej | rej | rej |
| `unsat` | 2 (N: 1) | 2 (N: 1) | rej | 1 | rej | rej | rej |
| `concept-id` | 1 | 1 | rej | 1 | 1 | 1 | 1 |
| `nontemplate-wins` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `arity` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `deduction-fails` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `unused` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `member-fn-template` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `member-class-partial` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `member-partial-primary` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `concept-dep` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `concept-dep-both` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `neg` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `nested-type-ref` | 2 | 2 | rej | 1 | rej | rej | rej |
| `nttp-in` | 2 | 2 | rej | 1 | rej | rej | rej |
| `nttp-conv` | 1 | 1 | rej | 1 | 1 | rej | rej |
| `access` | 2 | 2 | rej | 1 | 2 | 2 | 2 |
| `fold` | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `fold`, C++26 | 2 | 2 | 1 | 1 | (no C++26) | 1 | 1 |

## Clang's text

Clang 22, every rejected row of Tables 1 and 2: `error: no type named 'x' in 'Z'` at the name (4:57), then `note: while substituting into concept arguments here; substitution failures not allowed in
concept arguments`, then the satisfaction notes. Clang 19 (N rows): the same error and note, but the error is at the start of the argument (4:45), without the satisfaction notes.
Other kinds of failure have their own first line at level 22 (`cannot form a reference to 'void'`, `'x' is a private member of 'Pv'`, `value of type 'const Z' is not implicitly convertible to 'int'`,
`no member named 'x' in 'Z'`). In the two non-type rows (`nttp-in`, `nttp-conv`) clang 22 prints the error and then crashes.

## Rulings needed

1. **Level 22, how far?** (a) only where kiln normalizes to compare, or (b) also when a constraint is checked. (b) is what clang 22 and g++ do and the only way to
   clang's exact notes, but it makes programs that main accepts ill-formed. I recommend (b) limited to the path where an atom's concept argument has already failed to substitute (nothing is added to the successful path), provided both
   all-headers units stay at 0 new errors. `short-or` would then still be accepted.
2. **Level 19:** follow clang 19 fully, a hard error included when both sides are constrained and the atom names the parameter? I recommend yes; "accept" stays the answer for the brief's program.
3. **`fold` in C++26:** return 1 at both levels. I take this as given unless told otherwise.
4. **Not this package?** At level 19 kiln accepts `ttp-arg` and the N variants of the template template rows, which clang 19 rejects. Main does so today; it looks like a missing check, not a leak (not investigated).

## Not checked

Cause in each row: only the function template and guide rows were followed in the debugger (in WP-5740); the others are classified by their result and by the list of callers of the normal form.
`addr-member` returns 2 with clang 19 as well, so 2 may be kiln's right answer there at level 19. `access` returns 2 with all g++ too; clang 22 rejects, clang 19 returns 1.
g++ 13 has no `-std=c++26`; except for `fold`, the C++26 runs of all programs gave the C++20 answers in the other compilers. No standard header was compiled yet: there is no fix to measure.

## The programs

Every program = the common head, its own lines, then (unless it has its own `main`):

```cpp
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept Any = true;
template<class A, class B> concept Nx = Any<typename A::x>;
// variant N: concept Any = sizeof(X*) > 0;
template<class W> auto p(int) -> decltype(EXPR, 1) { return 1; }
template<class W> int p(long) { return 2; }
int main() { return p<Y>(0); }
```

The second set also has `template<class T> concept Ok = sizeof(T) > 0;`.

| name | lines | EXPR |
|---|---|---|
| fn-template | `template<class T> int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| fn-template-and | `template<class T> int q(T, int); template<class T> requires (V<T> \|\| Nx<Z, T>) int q(T, int);` | `q(W{}, 1)` |
| in-concept | `template<class T> concept Outer = Nx<Z, T> \|\| V<T>; template<class T> int q(T, int); template<Outer T> int q(T, int);` | `q(W{}, 1)` |
| member | `template<class T> struct M { static int q(int); static int q(int) requires (Nx<Z, T> \|\| V<T>); };` | `M<W>::q(1)` |
| member-perfect | `template<class T> struct M { static int q(int); static int q(int) requires (Nx<Z, T> \|\| V<T>); template<class U> static int q(U); };` | `M<W>::q(1)` |
| ctor | `template<class T> struct M { M(int); M(int) requires (Nx<Z, T> \|\| V<T>); };` | `M<W>(1)` |
| conversion | `template<class T> struct M { operator int(); operator int() requires (Nx<Z, T> \|\| V<T>); };` | `int(M<W>())` |
| operator | `template<class T> struct M { int operator+(int); int operator+(int) requires (Nx<Z, T> \|\| V<T>); };` | `M<W>() + 1` |
| addr-template | `template<class T> int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int);` | `static_cast<int (*)(W, int)>(q)` |
| addr-member | `template<class T> struct M { static int q(int); static int q(int) requires (Nx<Z, T> \|\| V<T>); };` | `static_cast<int (*)(int)>(M<W>::q)` |
| guide | `template<class T> struct G { G(T, int); }; template<class T> requires (Nx<Z, T> \|\| V<T>) G(T, int) -> G<T>;` | `G{W{}, 1}` |
| guide-guide | `template<class T> struct G { G(T, long); }; template<class T> G(T, int) -> G<T>; template<class T> requires (Nx<Z, T> \|\| V<T>) G(T, int) -> G<T>;` | `G{W{}, 1}` |
| guide-alias | `template<class T> struct G { G(T, int); }; template<class T> requires (Nx<Z, T> \|\| V<T>) G(T, int) -> G<T>; template<class T> using A = G<T>;` | `A{W{}, 1}` |
| class-partial | `template<class T, class U> struct S; template<class T> struct S<T, int> {}; template<class T> requires (Nx<Z, T> \|\| V<T>) struct S<T, int> {};` | `S<W, int>()` |
| var-partial | `template<class T, class U> constexpr int S = 0; template<class T> constexpr int S<T, int> = 1; template<class T> requires (Nx<Z, T> \|\| V<T>) constexpr int S<T, int> = 2;` | `S<W, int>` |
| partial-primary | `template<class T> struct S {}; template<class T> requires (Nx<Z, T> \|\| V<T>) struct S<T> {};` | `S<W>()` |
| ttp-fn | `template<class T> requires (Nx<Z, T> \|\| V<T>) struct G {}; template<template<class T> requires (Nx<Z, T> \|\| V<T>) class TT, class U> int h(U);` | `h<G>(W{})` |
| ttp-both | `template<class T> requires (Nx<Z, T> \|\| V<T>) struct G {}; template<template<class T> requires (Nx<Z, T> \|\| V<T>) class TT, class U> struct X {};` | `X<G, W>()` |
| ttp-arg | `template<class T> concept Ok = true; template<class T> requires (Nx<Z, T> \|\| V<T>) struct G {}; template<template<class T> requires Ok<T> class TT, class U> struct X {};` | `X<G, W>()` |
| default-ctor | `template<class T> struct M { M() = default; M() requires (Nx<Z, T> \|\| V<T>) = default; };` | `M<W>()` |
| copy-ctor | `template<class T> struct M { M() = default; M(const M&) = default; M(const M&) requires (Nx<Z, T> \|\| V<T>) = default; };` | `__is_trivially_copyable(M<W>)` |
| destructor | `template<class T> struct M { ~M(); ~M() requires (Nx<Z, T> \|\| V<T>); };` | `M<W>()` |
| nested-req | `template<class T> int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int); template<class U> concept Q = requires(U u) { q(u, 1); };` | `main` returns `Q<Y> ? 1 : 2` |
| redecl | `template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| friend | `template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int); template<class U> struct F { template<class T> requires (Nx<Z, T> \|\| V<T>) friend int q(T, int); };` | `(F<W>(), q(W{}, 1))` |
| direct | `template<class T> int q(T, int) { return 1; } template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int) { return 3; } int main() { return q(Y{}, 1); }` | own `main` |
| explicit-spec | `template<class T> struct M { static int q(int) { return 1; } static int q(int) requires (Nx<Z, T> \|\| V<T>) { return 1; } }; template<> int M<Y>::q(int) { return 5; } int main() { return 1; }` | own `main` |
| explicit-inst | `template<class T> struct M { static int q(int) { return 1; } static int q(int) requires (Nx<Z, T> \|\| V<T>) { return 1; } }; template int M<Y>::q(int); int main() { return 1; }` | own `main` |
| b-fn | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires Ok<T> int q(T, int); template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) int q(T, int);` | `q(W{}, 1)` |
| b-member | `template<class T> concept Ok = sizeof(T) > 0; template<class T> struct M { static int q(int) requires Ok<T>; static int q(int) requires (Ok<T> && (Nx<Z, T> \|\| V<T>)); };` | `M<W>::q(1)` |
| b-class-partial | `template<class T> concept Ok = sizeof(T) > 0; template<class T, class U> struct S; template<class T> requires Ok<T> struct S<T, int> {}; template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) struct S<T, int> {};` | `S<W, int>()` |
| b-var-partial | `template<class T> concept Ok = sizeof(T) > 0; template<class T, class U> constexpr int S = 0; template<class T> requires Ok<T> constexpr int S<T, int> = 1; template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) constexpr int S<T, int> = 2;` | `S<W, int>` |
| b-guide | `template<class T> concept Ok = sizeof(T) > 0; template<class T> struct G { G(T, int) requires Ok<T>; }; template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) G(T, int) -> G<T>;` | `G{W{}, 1}` |
| b-addr | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires Ok<T> int q(T, int); template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) int q(T, int);` | `static_cast<int (*)(W, int)>(q)` |
| b-default-ctor | `template<class T> concept Ok = sizeof(T) > 0; template<class T> struct M { M() requires Ok<T> = default; M() requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) = default; };` | `M<W>()` |
| b-partial-primary | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires Ok<T> struct S {}; template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) struct S<T> {};` | `S<W>()` |
| b-ttp-fn | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires Ok<T> struct G {}; template<template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) class TT, class U> int h(U);` | `h<G>(W{})` |
| b-ttp-fn2 | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires (Ok<T> \|\| Nx<Z, T>) struct G {}; template<template<class T> requires Ok<T> class TT, class U> int h(U);` | `h<G>(W{})` |
| fn-template-one | `template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| member-one | `template<class T> struct M { static int q(int) requires (Nx<Z, T> \|\| V<T>); };` | `M<W>::q(1)` |
| earlier-wins | `template<class T> int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, long);` | `q(W{}, 1)` |
| b-later-decides | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires Ok<T> int q(T, int); template<class T> requires (Ok<T> && (Nx<Z, T> \|\| V<T>)) int q(T, long);` | `q(W{}, 1)` |
| short-or | `template<class T> requires (V<T> \|\| Nx<Z, T>) int q(T, int);` | `q(W{}, 1)` |
| short-and | `template<class T> int q(T, int); template<class T> requires (!V<T> && Nx<Z, T>) int q(T, int, int = 0);` | `q(W{}, 1)` |
| unsat | `template<class T> int q(T, int); template<class T> requires Nx<Z, T> int q(T, int);` | `q(W{}, 1)` |
| concept-id | `template<class T> concept Outer = Nx<Z, T> \|\| V<T>;` | `(Outer<W> ? throw 0 : 0)` |
| nontemplate-wins | `int q(Y, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| arity | `template<class T> int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T);` | `q(W{}, 1)` |
| deduction-fails | `template<class T> int q(T, int); template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T*, int);` | `q(W{}, 1)` |
| unused | `template<class T> requires (Nx<Z, T> \|\| V<T>) int q(T, int);` | `0` |
| member-fn-template | `template<class O> struct M { template<class T> static int q(T, int); template<class T> requires (Nx<O, T> \|\| V<T>) static int q(T, int); };` | `M<Z>::q(W{}, 1)` |
| member-class-partial | `template<class O> struct M { template<class T, class U> struct S {}; template<class T> struct S<T, int> {}; template<class T> requires (Nx<O, T> \|\| V<T>) struct S<T, int> {}; };` | `typename M<Z>::template S<W, int>()` |
| member-partial-primary | `template<class O> struct M { template<class T> struct S {}; template<class T> requires (Nx<O, T> \|\| V<T>) struct S<T> {}; };` | `typename M<Z>::template S<W>()` |
| concept-dep | `template<class T> int q(T, int); template<class T> requires (Nx<T, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| concept-dep-both | `template<class T> concept Ok = sizeof(T) > 0; template<class T> requires Ok<T> int q(T, int); template<class T> requires (Ok<T> && (Nx<T, T> \|\| V<T>)) int q(T, int);` | `q(W{}, 1)` |
| neg | `template<class T> int q(T, int); template<class T> requires (!Nx<Z, T>) int q(T, int);` | `q(W{}, 1)` |
| nested-type-ref | `template<class A, class B> concept Rx = Any<A&>; template<class T> int q(T, int); template<class T> requires (Rx<void, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| nttp-in | `template<int I> concept Pos = I >= 0; template<class A, class B> concept Ix = Pos<A::x>; template<class T> int q(T, int); template<class T> requires (Ix<Z, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| nttp-conv | `struct NC { static constexpr Z x{}; }; template<int I> concept Pos = I >= 0; template<class A, class B> concept Ix = Pos<A::x>; template<class T> int q(T, int); template<class T> requires (Ix<NC, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| access | `class Pv { using x = int; }; template<class T> int q(T, int); template<class T> requires (Nx<Pv, T> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
| fold | `template<class... X> concept All = (Any<typename X::x> && ...); template<class T> int q(T, int); template<class T> requires (All<Z, Z> \|\| V<T>) int q(T, int);` | `q(W{}, 1)` |
