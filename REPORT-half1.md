# WP-5661, first half: routes for the qualifier of a dependent member access

Base: main 301d44dbb. No code is committed. A throwaway change (21 lines added, 7 removed) was built to test the rule; "with the rule" below is its output.

## Answer

1. "Whenever the lookup at the definition is complete and non-dependent" does NOT hold "whatever the object is". It depends on the class of the object, because that class is searched first.
   For an object of type `T` it never holds. The standard has this very case as an example ([temp.dep.type]/5, Example 4: `t.A::f()` is dependent "even though A is ::A here").
2. It holds for one more group than today: **local classes** of a template (and classes nested in them) without a dependent base, and classes whose only "dependent" base is an enclosing class.
   The client's second program (`struct L : legacy::In::Base {} l; l.legacy::In::Base::m()`) gets its three routes in all three namespace forms (alias, using-directive, inline).
3. It does NOT hold for the client's first program (`this->legacy::In::Base::m()` with a dependent base `B0<T>` beside the non-dependent one).
   A specialization of `B0` can have a member `legacy`. This is WP-5595's case with a namespace in the place of the type alias; no rule separates the two. See ruling 1.
4. It does NOT hold for a named member class of a class template (`M x; x.legacy::...`): `template <> struct A<int>::M` can add the name, and clang then calls another function.
5. WP-5764 (definition-only records) touches the same function and already gives the client evidence for all excluded forms. This change should be made on top of its head. See "Overlap".
6. Found on the way: kiln itself calls another function than clang in 17 of the programs below. See "A defect in main".

## The rule by the text (working draft, 2026-12-23)

- [basic.lookup.qual.general]/2: the first name of the qualifier after `.` / `->` is a member-qualified name; its lookup context is the type of the object expression.
- /3: it is looked up in that class. Only "if nothing is found ... and [it] is not dependent, it undergoes unqualified lookup". Note 2: in a specialization no name is dependent, so the class is searched there.
- [temp.dep.type]/5: the name is dependent if (5.2) the lookup context is dependent and not the current instantiation, or (5.4) it is the current instantiation, has at least one dependent base class, and the lookup finds nothing.
- [temp.dep.type]/1: the current instantiation is the class template or nested class whose definition (or member's definition) the name is in, and (1.5) **in the definition of a templated function, the name of a local class**.
- [temp.dep.type]/3: a base that is itself the current instantiation (an enclosing class) is not a dependent base.
- [temp.dep.type]/10.3: a nested class that is a direct member of the current instantiation is a dependent type. Outside its own definition it is not the current instantiation.
- C++17 / C++20 ([basic.lookup.classref]/4) say the same order: first the class of the object, "otherwise ... the context of the entire postfix-expression".

So the definition's answer for the first name is final exactly when the object's class is
  (i) not declared in a template, or
  (ii) the current instantiation: the class whose member is being parsed, a class enclosing it (both already have routes today), or **a complete local class of a templated function**,
and, for (ii), every base at every depth is a class not declared in a template or again a class of (ii).
The later names (`In::Base` after `legacy`) are looked up in the namespace found, from the place where they are written, and are final when the first one is.
One addition goes past the letter of the text: a class nested in a local class (`L::M m;`) is dependent by 10.3, but nobody can specialize it or define it elsewhere, so nothing else can be found. The rule includes it (program d7).

## Programs

All start with these lines; 1 = the namespace found at the definition, 2 = a class member `N` found in the object's class:
```
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN { };
```
C++20. The C++17, C++23 and C++26 answers are the same for every program of the first two sets (83 programs; e6 and k13 are not valid C++17); the 14 programs `m*` were run at C++20 only.

### Gets a route with the rule: nothing can hide the name
`d1-local`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> int g(T) { struct L : B1, B2 { } l; return l.N::B::m(); }
int main() { return g(0); }
```
`d4-local-of-local`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> int g(T) { struct K : B1, B2 { }; struct L : K { } l; return l.N::B::m(); }
int main() { return g(0); }
```
`d9-local-enclosing-base`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> struct C : B1, B2 { int g() { struct L : C { } l; return l.N::B::m(); } };
int main() { return C<int>{}.g(); }
```
`b5-enclosing-as-base`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> struct A : B1, B2 { struct I { struct C; }; };
template <class T> struct A<T>::I::C : A<T> { int g() { return this->N::B::m(); } };
int main() { return A<int>::I::C{}.g(); }
```
`d8-local-in-depbase-class`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> struct C : T { int g() { struct L : B1, B2 { } l; return l.N::B::m(); } };
int main() { return C<HN>{}.g(); }
```
`d7-local-of-local-nested`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> int g(T) { struct L { struct M : B1, B2 { }; }; typename L::M m; return m.N::B::m(); }
int main() { return g(0); }
```
`k8-local-concrete-tmpl-base`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> struct Z : B1, B2 { };
template <> struct Z<int> : X { };
template <class T> int g(T) { struct L : Z<char> { } l; return l.N::B::m(); }
int main() { return g(0); }
```
`k3-local-data-member`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
template <class T> int g(T) { struct L : B1, B2 { T N; } l; return l.N::B::m(); }
int main() { return g(0); }
```
Also admitted, same answers (1 from all six): d6 (generic lambda), k2 (the first name declared again after the template), k4 (member function named `N`), k6 (type alias first), k11, k14, k17 (`l.O::B::m(t)`), k19 (friend function defined in the class), m4, m10, m11 (pointer, array, reference, temporary). k15: a block-scope namespace alias; all six give the alias.
k16 (`p->Mm::Q::~Q()` on a local class): 1 from both g++ and kiln; both clang versions reject the program ("use of undeclared identifier 'Mm'").

### Stays without a route: a specialization can hide the name
`a1-T-object`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 2, kiln 19: 2 | route today: no, with the rule: no
```
template <class T> int g(T x) { return x.N::B::m(); }
int main() { return g(X{}); }
```
`b3-ci-depbase-beside`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct B0 { };
template <class T> struct C : B0<T>, B1, B2 { int g() { return this->N::B::m(); } };
template <> struct B0<int> : HN { };
int main() { return C<int>{}.g(); }
```
`b3t-type-first`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
using AL = B1; template <class T> struct B0 { };
template <class T> struct C : B0<T>, B1, B2 { int g() { return this->AL::m(); } };
template <> struct B0<int> { using AL = B2; };
int main() { return C<int>{}.g(); }
```
`c1-member-class-object`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct A { struct M : B1, B2 { }; int g() { M x; return x.N::B::m(); } };
template <> struct A<int>::M : X { };
int main() { return A<int>{}.g(); }
```
`b6-member-class-base`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct A { struct M : B1, B2 { }; struct D : M { int g() { return this->N::B::m(); } }; };
template <> struct A<int>::M : X { };
int main() { return A<int>::D{}.g(); }
```
`d2-local-depbase`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> int g(T) { struct L : T { } l; return l.N::B::m(); }
int main() { return g(X{}); }
```
`d5-local-memberclass-base`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct A { struct M : B1, B2 { }; int g() { struct L : M { } l; return l.N::B::m(); } };
template <> struct A<int>::M : X { };
int main() { return A<int>{}.g(); }
```
`d11-local-enclosing-base-dep`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct C : T, B1, B2 { int g() { struct L : C { } l; return l.N::B::m(); } };
int main() { return C<HN>{}.g(); }
```
`m6-local-base-enclosing-otherargs`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct C : B1, B2 { int g() { struct L : C<T *> { } l; return l.N::B::m(); } };
template <> struct C<int *> : X { };
int main() { return C<int>{}.g(); }
```
`c3-forward-member-class`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: no
```
template <class T> struct A { struct F; int g(F *x) { return x->N::B::m(); } };
template <class T> struct A<T>::F : X { };
int main() { A<int>::F f; return A<int>{}.g(&f); }
```
Same result (excluded; clang 2, g++ 1): d3 (dependent base through another local class), k7 (type first), k10, k12, m1, m2 (`T...` as bases), m3 (`decltype(t)`), m5 (alias of `T`), m7, m8 (member template), m9; a2, a3, a5, b11, b12 (other specializations).
c2 (an object of an unnamed member class) gives 1 everywhere and cannot be specialized either. I left it out: by the text it is dependent (10.3), and nobody asked for it.

### The hardest case found: a name added to the namespace between the definition and the instantiation
`k1-second-later-local`  clang 19: 2, clang 22: 2, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: no, with the rule: yes
```
namespace N1 { using B = B1; }
namespace O { using namespace N1; }
template <class T> int g(T) { struct L : B1, B2 { } l; return l.O::B::m(); }
namespace O { using B = B2; }
int main() { return g(0); }
```
clang looks up the SECOND name (`B`) again when it instantiates and takes the later declaration; g++, kiln and the standard keep the definition's. The same program with `this->` or with a concrete object gives 1 everywhere, with an object of type `T` clang gives 2 as well.
So the route on `B` is right for the standard and for what kiln compiles, and differs from clang if somebody adds the name in between. The recorder cannot see that at the definition. I propose to accept this and to say it in the spec.

### A class that is not complete where the qualifier is written
`e1-trailing-later-member`  clang 19: 1, clang 22: 1, g++ 14: 1, g++ 16.1: 1 | kiln 22: 1, kiln 19: 1 | route today: yes, with the rule: yes
```
struct R1 { char c[1]; }; struct R2 { char c[2]; };
struct Q1 { R1 m(); }; struct Q2 { R2 m(); };
namespace O { using B = Q1; }
template <class T> struct C : Q1, Q2 { auto g(T) -> decltype(this->O::B::m()); struct O { using B = Q2; }; };
int main() { return sizeof(C<int>{}.g(0)); }
```
A member declared later has the same name, so the program is ill-formed, no diagnostic required ([class.member.lookup]). All six compilers take the namespace, and main already records a route here. In e1 to e7 only e3 (a `noexcept` operand, a complete-class context) gives 2, in all six; there the class member is found at the definition and no route is recorded. The new part of the rule requires a complete local class.

I found no program in which kiln's own instantiation, g++ or the standard takes a class member while the rule gives a route. For clang the only difference found is k1.

## What main records today

`N` and `B` have an entry with the entity and no route (`RouteState::NotInScope`) in every program of both groups above. A route is recorded for a concrete object, for `this->` / an enclosing class without dependent bases, and for a `::`-rooted qualifier.
The client's second program (alias form), today and with the rule:
```
main:  3:75-3:81  nns  'legacy' -> legacy@1:11 in=g@3:24
rule:  3:75-3:81  nns  'legacy' -> legacy@1:11 in=g@3:24 routes=ord(::->legacy@2:11)
       3:83-3:85  nns  'In' -> legacy::In@1:30 q=3:75 in=g@3:24 routes=qual(legacy@1:11->legacy::In@1:30)
       3:87-3:91  nns  'Base' -> legacy::In::Base@1:42 q=3:83 in=g@3:24 routes=qual(legacy::In@1:30->legacy::In::Base@1:42)
```
These routes equal those of the same text on a concrete object (`struct Y : legacy::In::Base {}; int ctl(Y l)`) in all three namespace forms.

## Where, and what replaces it

`Sema::member_class_is_dependent_qualifier_scope` (crates/kiln_sema/src/class/access.rs, WP-5523) decides it; `act_on_nested_name_component` and `note_written_nns` ask it. Two conditions change:
- "`C` encloses the point of use" becomes "... or `C` is a complete local class (`Sema::is_local_class`)";
- in `has_dependent_bases_fail_closed`, "a base of dependent type excludes" becomes "... unless that base is itself such a class" (then its own bases are checked).
Objects of dependent type never reach this function and stay excluded. The change is in proto-half1.patch.

Checked with the throwaway build: of the 97 programs, 25 gain routes (61 entries); every other dump line is identical. The dump of the client's second program (alias form) is byte-identical between the text and a PCH; with a module the rows carry the same routes. No new field, no format step: an older PCH or module file only lacks the route.
Conformance corpus (10554 files, each at its own standard, without keys): no dump line changes. 259 files need runner arguments and were skipped; none of them contains a qualified member access. So no golden moves, and the corpus has no test of these forms: the tests must be added.
NOT run: every cargo test and gate, the dump comparison at level 19 or with keys, requalification (by reading the code: `DependentMemberQualifier` refuses only accesses kept as dependent expressions, and the `m` of these programs is resolved at the definition; a test must pin it).

## Overlap with WP-5764

WP-5764 (branch head 029f54844, not on main) renames this function to `member_class_def_only_site` and records what the definition found for every excluded entry, with a reason and whether the class has a dependent base.
- The forms admitted here would move from its record to a proven route ("no entry has both kinds"). Its spec text and its test `def_only_routes.rs` for local classes change with it; the client must expect it.
- Its answer `base=no` is not a proof: it is also given for a member class, where c1 shows another function being called. Local classes are the part of it that is proven.

## A defect in main (separate package)

For an object of a **local or member class** whose class gets `N` from a specialization, clang calls the class member's function and kiln the definition's. All with exit code 0 and no message:
c1, c3, d2, d3, d5, d11, k7, k10, k12, m1, m2, m3, m5, m6, m7, m8, m9 (clang 19 and 22: 2, kiln at both levels: 1). a6 (`x->M::Q::~Q()`) differs from clang 22 only.
g++ agrees with kiln; the standard ([temp.dep.type]/5.2, 5.4) agrees with clang. So "no wrong image today" is not true against clang.
By reading: `pattern_object_dependent` (templ/subst/exprs.rs) answers "known" for every record type, so the first name is not looked up again (WP-3406 covered objects of type `T` only).
In b2, b3, b3t, b5d, b6 the standard also says 2, but all four other compilers and kiln give 1.
k1 (local and `T`) is a second difference: there clang departs from the standard.
k9 (`struct L { struct F; }; struct L::F : X {};` then `typename L::F f;` in a function template) is valid; both clang and g++ versions accept it, kiln reports an incomplete type.

## Size

Small. About 30 changed product lines in two functions, the spec text (18.16.1 and 18.16.9), one changelog entry, and tests: the client's local-class program in three namespace forms, one test per boundary above, PCH and module, requalification. No format numbers.
The writing is minutes; the elapsed time is builds and gates (measured here on a loaded host: 5 minutes for a release build, about 10 for the corpus comparison; the gates are not measured).

## Rulings needed

1. The client's first program (`this->` with a dependent base). (a) Keep it excluded, and the client uses WP-5764's record; or (b) record a proven route because all four compilers and kiln bind at the definition even when a specialization hides the name (b2, b3).
   (b) contradicts [temp.dep.type]/5.4 and would admit WP-5595's `this->AL::m()` by the same argument. I recommend (a). The program as a test then pins "no route".
2. Build on WP-5764's head? I recommend yes.
3. Accept the k1 difference from clang, stated in the spec? I recommend yes.
4. The defect above: its own package? It should come before anybody relies on these entries for member classes.
