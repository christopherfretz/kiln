# WP-5740 step 1: headers of the substitution keys of alias guides (report before code)

Base: main 301d44dbb. Unless said otherwise every program was run with
`-std=c++20 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs`, once with `-fclang-compat=22`
and once with `-fclang-compat=19`; the two levels gave the same result. "Stops" = `distinct substitution keys
share the header '...'`. Other compilers: clang 22.1.8, clang 19.1.7, g++ 14.2.0. Counts come from a throwaway
prototype of the new text (not committed). "Reading" = read in the code, not probed.

## The three lines

1. **New text.** After the alias's place the header names, in brackets, the SOURCE guide exactly as that guide's own
   key names it. For `template<C1 T> using A = G<T>;` (prototype output, places shortened to line:column):
   - written guide: `sat:<deduction guide for A>@7:16[<deduction guide for G>@4:16]<Y>`
   - implicit guide from a constructor: the same form, the place is the constructor's: `...A>@7:16[<deduction guide for G>@3:27]<Y>`
   - copy deduction candidate: `...A>@7:16[copy <deduction guide for G>@3:23]<Y>` (place of the class template)
   - hypothetical `C()`: `...AK>@10:22[default <deduction guide for K>@6:29]<int>`
   - aggregate guide: `...AH>@9:16[aggregate(type-parameter-0-0) <deduction guide for H>@5:23]<int>` (canonical parameter types)
   - alias of an alias (`B` -> `A` -> `G`): the innermost source only: `...B>@8:16[<deduction guide for G>@3:27]<Y>`. An alias has
     one target, so (alias, innermost source) is unique; the steps between add nothing.
2. **Keys that change text.** Both all-headers units (libstdc++ and libc++, c++20 and c++23, both levels): **0** (no alias guide
   has a key there). Corpus (10488 files, both levels, none missing): **5** keys, all in
   `tests/conformance/over.match.class.deduct/p3-alias-guide-constraints.cpp`. If ruling 1 below is accepted: 8 keys in 3 files.
   No committed `.refs` golden holds such a header.
3. **The brief's direction is right but not enough.** The same stop happens with NO alias, because the copy candidate, `C()`, the
   aggregate guide and inherited guides are all placed at the class template; and two EQUAL aggregate guides are two
   declarations with two keys (`G a{1}; G b{2};`), which no header text can or should separate.

## Programs that stop on main

Common head: `template<class T> concept C1 = sizeof(T) > 0; struct Y {};`

| name | program | clang 22 / 19 / g++ | with the prototype |
|---|---|---|---|
| a1 | `template<class T> struct G { G(T, int); G(T, long); }; template<class T> G(T, int) -> G<T>; template<C1 T> using A = G<T>; A a{Y{}, 1};` | ok / ok / ok | passes, 3 keys, 3 headers |
| a2 | `#include <tuple>` `template<class... T> using T3 = std::tuple<T...>; T3 t{1, 2, 3};` | ok / rejects / ok | passes, 3 headers |
| a3 | `template<class T> struct G { G(T, int) requires C1<T>; G(T, long) requires C1<T>; }; template<class T> using A = G<T>; A a{Y{}, 1};` | ok / ok / ok | passes |
| nn | a1 with `template<C1 T> using B = A<T>; B a{Y{}, 1};` | ok / ok / ok | passes |
| k4 | `struct S {}; template<class T> struct G { G(T*) requires C1<T>; G(G const&) requires C1<T>; }; template<class T> G(T*) -> G<T> requires C1<T>; template<class T> using A = G<T>; S s; A a(&s); G b(&s); A c(a); A d(&s);` | ok / rejects / ok | passes |
| g4 | `template<C1 T> struct G { T t; }; template<C1 T> using A = G<T>; A a{1}; A b{a};` | ok / ok / ok | passes |

**Without any alias** (not in the brief):

| name | program | clang 22 / 19 / g++ | what collides | with the prototype |
|---|---|---|---|---|
| g1 | `template<C1 T> struct G { T t; }; G a{1}; G b{2};` | ok / ok / ok | the SAME aggregate guide, formed twice | only with sharing |
| g2 | `template<C1 T> struct G { T t; int u; }; G a{1}; G b{2, 3};` | ok / ok / ok | two aggregate guides | passes (text) |
| g3 | `template<C1 T> struct G { T t; }; G a{1}; G b{a};` | ok / ok / ok | aggregate, copy | passes (text) |
| g6 | `template<C1 T = int> struct H {}; H a; H b{a};` | ok / ok / ok | `C()`, copy | passes (text) |
| g8 | `template<C1 T> struct B { B(T); B(T, int); }; template<C1 T> struct D : B<T> { using B<T>::B; }; D a{1}; D b{1, 2}; D c{a};` | reject / reject / reject in c++20; g++ accepts in c++23 | inherited guides | passes (text) |
| e2 | constrained class template undefined at its first CTAD use, inside SFINAE (invalid: all three others reject, Kiln accepts) | reject x3 | the copy guide, formed twice | only with sharing |

Class guides without a place of their own would print `<deduction guide for G>@2:23[copy]`, `[default]`, `[aggregate(...)]`;
an inherited guide `<deduction guide for D>@3:23[<deduction guide for B>@2:27]`.

**Still stops with the new text, and is wider than guides:** two templates written by one macro body have the same place.
`#define F(X) template<C1 T> int f(T, X);` / `F(int) F(long)` / `int x = f(Y{}, 1);` stops with `sat:f@3:33<Y>`, a plain function
template, valid everywhere. Same for two guides from one macro (no alias) and for two constrained constructors from one macro (through an alias too). The place prints the
spelling position only. Not an alias-guide defect.

## The second defect: one header line for several keys

`dump_key_blocks` builds one text block per key (header line and body), sorts the blocks and then calls `blocks.dedup()`.
Keys whose whole block is equal become one block. Confirmed: with only that call removed, a1 prints 3 blocks (main 1), a3 prints 2 (main 1).
In a2 two equal headers stay visible because the bodies differ. A key is committed once, so the call can only hide
keys that share a header. Removing it changed no line in either all-headers unit, nor in the corpus files that have guide keys.
Once headers are unique it hides nothing in a passing dump, but it hides the evidence in a failing one: proposal, remove it.

## Client constraint: what tells the guides of one alias apart

- The key's `template` field stays the guide declaration; nothing in the proposal touches it. Each alias guide is its own declaration (reading).
- All guides of one alias have the alias's place, so place does not separate them. What does (reading):
  `instantiated_from(pattern)` of the alias guide is the source guide's pattern; for a constructor's guide, `instantiated_from` of that is the constructor;
  for a written guide there is none and the IMPLICIT flag is not set. Copy, `C()` and aggregate guides are IMPLICIT with
  no `instantiated_from` and differ only by parameters (one parameter equal to the return type; none; otherwise aggregate).
- Exception: two equal aggregate guides are two declarations that nothing separates. A client joining by id sees two guides where the program has one.

## Can the header depend on evaluation order?

The text uses only names, places and canonical parameter types: no ordinal, no declaration id. Probed: one program with 6 deductions through
`G`, `A`, `B`, `AH`, written in the opposite order on one line, gives the same 12 guide headers at both levels; g3 with its uses swapped also gives the same key lines.
This holds only if equal aggregate guides are shared; numbering them instead would depend on order.

PCH and modules (prototype): alias guides of written guides and constructors keep the same headers through a PCH and through a module. The aggregate guide does NOT: the prototype's
sharing map is not in the PCH, so a header's `AH ph{1};` and the user's `AH h{2};` form it twice and the dump stops. So sharing must survive a PCH:
either a new map in the snapshot (needs a PCH FORMAT number), or an index rebuilt after loading from `ctad_origin`, which the PCH
already carries and which marks aggregate guides (reading, not tried; would need no number).

## `row entry 3 is outside its recorded region`: another defect

**Cause: normalizing a constraint reports a substitution failure outside any SFINAE trap.** It has nothing to do with key headers, aliases, or guides.
This stops the same way (key 2 row entry 3) with two plain function templates:

```cpp
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept Any = true;
template<class A, class B> concept Nx = Any<typename A::x>;
template<class T> int q(T, int);
template<class T> requires (Nx<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int g = p<Y>(0);
```

- Chain (debugger): `order_template_candidates` -> `more_constrained` -> `normal_form` -> `normalize_concept_id` substitutes the parameter mapping
  (`typename A::x`, `A` = `Z`). It uses the result with `.ok()?` but the error has already been emitted, with no trap of its own.
  The satisfaction check before it hits the same error twice, each time inside a trap.
- Control: the hit happens only when two candidates are ordered. Without the first `q` there are 2 hits, all trapped, and no stop; with it 3 hits.
  A guide always competes with the constructor's implicit guide, which is why the given program shows it.
- The error lands in the enclosing deduction of `p`. So the failing name becomes a row of `p`'s key, outside its region. The check is right.
- **It also changes the program.** `int main() { return p<Y>(0); }` for the program above, and for the given one: Kiln 2 at both levels, clang 19 returns 1,
  clang 22, g++ 14 and g++ 16.1 reject. With a direct call `q(Y{}, 1)` Kiln rejects at both levels; clang 19 accepts, clang 22 and g++ reject.
  `requires(U u) { q(u, 1); }` is silently false in Kiln, true in clang 19, a hard error in clang 22.
- The spec (sema-templates, `normalize`) says such a failure makes the program ill-formed, as in clang 22. Level 22 should therefore be a hard error and level 19 should accept.
  That is a semantic change with its own tests, so I propose its own package. Not confirmed by a fix.

## Side finding, also separate

Valid code rejected at both levels, with or without keys; the three other compilers accept:
`template<class O> struct M { template<C1 T> struct G { G(T, int); }; }; M<int>::G a{1, 2};` and
`template<class T> struct G { G(T, int); }; template<class O> struct M { template<C1 T> using A = G<T>; }; M<int>::A a{1, 2};`
-> `kiln: internal error: atomic constraint 'C1<T>' is still value-dependent after substitution with concrete arguments`.
A member alias with its own constraint is one of the forms this package would like to test.

## Not proved, not run

- `deduce:` headers of guides carry the signature but no place. I found no program where two of them collide (two tries); not excluded. The prototype leaves them as they are.
- `spec=` on rows prints only `<deduction guide for A>@3:19` for every guide of the alias. It is not key text; left alone.
- The program added for WP-5676 (`O::nope || T::v`) makes no guide key on main, so the new text was not seen on it. To be run on WP-5676's build.
- `kiln_entry_cost`, unit tests and the written-refs goldens were not run on the prototype. No arm64 run.
- "Level 19" is `-fclang-compat=19` with this host's headers, not the LLVM 19 header tree.
- The corpus run looked for changed text in files whose dump has a `sat`, `default` or `nttp-type` key of a guide, or where the check fired. The all-headers units were compared in full.

## Rulings needed

1. Extend the package to class guides without a place of their own (copy, `C()`, aggregate, inherited)? Recommended: g3 and g6 are plain valid code with the same defect. It changes key text of guides that are
   not alias guides (3 more corpus keys, 0 in the all-headers units), which the brief forbids today.
2. Share equal aggregate guides (one declaration per class template and parameter types)? Recommended: g1 stops without it, and it is the "equal guides share ONE key" rule.
   May I try the rebuilt index first, and get a PCH FORMAT number only if it does not work?
3. Remove `blocks.dedup()`? Recommended.
4. A separate package for the normalization failure (wrong value at level 19, missing hard error at level 22)?
5. A separate package for the internal error on constrained member templates?
6. A separate package for templates written by one macro body (same place, any template kind)?
