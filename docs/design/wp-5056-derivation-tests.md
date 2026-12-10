# WP-5056 design: derivation tests that must instantiate ([temp.inst]/2)

Binding design for WP-5056 (PR #1612, head 675329b2; line numbers below are at that head). Every expected output was
run on clang++-19 and clang++-22 (g++-14 where a row names it); the spec was prototyped on the head except what §5
lists. Nothing here was pushed.

## 1. The predicate (one helper; clang `Sema::IsDerivedFrom(Loc, Derived, Base)`)
`Sema::derived_from_at(derived: QualType, base: QualType, loc: Loc) -> bool`, moved next to `is_derived_from` in
`conv/bases.rs` (callers are in conv/, overload/, init, class/). Steps, in this order:
1. Either type is not a class, or `same_class(d, b)`: **false, nothing instantiated**.
2. `derived`'s or `base`'s definition is already INVALID: **false, nothing instantiated** (clang tests this first).
3. `let _ = require_complete_silent(derived, loc)`: an undefined class template specialization is instantiated at
   `loc`. Its result is NOT the answer. Errors inside the instantiation are diagnosed as always ("requested here" at
   `loc`); an undefined template / plain incomplete class is not diagnosed. `base` is never instantiated. The class is
   not noted as complete-required (clang `isCompleteType`).
4. After the attempt: `derived` neither COMPLETE nor BEING_DEFINED: **false**. `derived` INVALID now (this
   instantiation failed): **false**. (Deviation, recovery only: clang's first test answers by the bases, every later
   one false. Keeps the approved goldens.)
5. Otherwise the pure walk `is_derived_from(d, b)`: a class BEING_DEFINED (or being instantiated) answers by its
   base-clause (clang `!isCompleteType && !isBeingDefined -> false`). Ambiguous/inaccessible bases are still "derived".
The head's helper mishandles a class being defined because it returns `require_complete_silent(..) && ..`. `loc` is the begin of the source
expression whenever the site has one (`ArgInfo::expr`, `e`), else the candidate set's `loc`; never `Loc::INVALID`
then (main prints a "requested here" note with no location today: `char f(Meta); f(get())`).
Reference-relatedness is the ONE composed form: `complete_derived(t2, t1, loc) = require_complete_silent(t2, loc) &&
derived_from_at(t2, t1, loc)` (clang `CompareReferenceRelationship`: `isCompleteType(T2) && IsDerivedFrom`), so a
being-defined class is NOT reference-related to its base.

## 2. Call sites
MUST change (P = `same_class || derived_from_at`):
| site | rule, clang function | predicate / gate |
|---|---|---|
| ics.rs:356 `try_implicit_conversion` class to class | [over.best.ics]/6, [over.ics.user]/4; `TryImplicitConversion` | P at arg begin; all modes. Replaces the `complete_class` gate (today the first use is a user conversion through the copy ctor: ranking is order-dependent, `rank` below) |
| ics.rs:434 `ref_related` (+ `loc` param; callers 499, 805, init.rs:2484) | [dcl.init.ref]/4; `CompareReferenceRelationship` | `complete_derived`; adds the invalid rule |
| conv/mod.rs:1008 real reference binding | same | `complete_derived` at `begin_loc(e)`, then `find_base`. Today it binds a being-defined derived class directly (accepts what clang rejects) |
| ics.rs:979 `single_elem_of_class` | [over.ics.list]/3; `TryListConversion` | P; loc = `l.lbrace`, except clang-compat>=22 with a non-aggregate target: the element's begin. No std gate (clang has no braced argument before C++11) |
| ics.rs:2089-2101 `add_conversion_candidate`, class target | [over.match.copy]/1.2; `AddConversionCandidate` | result by value: `!require_complete_silent(rty, at)` -> `BadFinalConversion` (clang `isCompleteType(From->getBeginLoc(), ConversionType)`; a being-defined result is not viable). Then identity if same, derived-to-base if `derived_from_at(rty, to, at)`. A reference result has no completeness test (being-defined counts) |
| ics.rs:1988 `is_trivial_class_conversion` | `ovl_fail_trivial_conversion` | keep the head's code (source is complete here; invalid source stays trivial) |
| init.rs:2217 aggregate single element | [dcl.init.list]/3.2; `TryListInitialization` DR1467 block | P at `l.lbrace` **and `self.std >= Cxx11`** (C++03 gating). The element is then initialized by `init_from_expr`, errors at the ELEMENT's begin |
| init.rs:358 any class, clang 19 | DR1467 as clang 19 | `clang_compat < 22 && self.std >= Cxx11`, P at `l.lbrace` |
| init.rs:1372 `_Atomic` class | clang extension | keep the head's code |
| class/construct.rs:92 `construct_from_class_in` | [dcl.init.general]/16.6.2; `InitializeFrom` -> `TryConstructorInitialization` | same class: as today (needs `complete_class`). Else `derived_from_at(src, to, begin_loc(e))` -> constructors ([over.match.ctor]) with `definition(source)`; else `None`. A being-defined derived source takes the constructor path |
| class/ctor_select.rs:109 `same_or_derived` | same | P at `loc` (drop `complete_class`) |
| conv/scs.rs:688 `member_pointer_conversion` | [conv.mem]/2; `IsMemberPointerConversion` | `derived_from_at(to_class, from_class, loc)`: instantiates the TO class only |
| conv/scs.rs:663 pointer conversion | [conv.ptr]/3; `IsPointerConversion` | `derived_from_at(from_pointee, to_pointee, loc)` (same behaviour, plus invalid rule and a real `loc`) |
Stay on the pure `is_derived_from` (no instantiation: their classes were completed by the conversion being ranked or
are only described): ics.rs:696 (object argument; being-defined already right, WP-4814), 1156 and init.rs:2780 (a
`try_implicit_conversion` follows and decides), 1547, 1650, 2236, 2261, best.rs:317/320, builtin.rs:768,
overload/diag.rs:264, scs.rs:787, ctor_select.rs:343, init.rs:1975 (2029, 3125), class/access.rs. Out of scope:
expr.rs:6544/6561 (casts), deduction, `__is_base_of`.
Language modes: only the two init.rs rows have a std gate; only init.rs:358 and the ics.rs:979 note location depend
on clang-compat. Everything else is identical in C++03/11/17/23 and compat 19/22.

## 3. Test matrix (clang 19 and 22 agree on every row; g++-14 where noted)
Prelude A: `struct Meta { int d; }; template<class T> struct D : Meta {};`
| test | source (after its prelude) | expected |
|---|---|---|
| C++03 gating c++03 | A + `struct E : Meta {}; extern D<long> x; extern E e; extern Meta mm;` then lines 7-9 `Meta m = {x};` `Meta m1 = {e};` `Meta m2 = {mm};` | `-std=c++03`: exactly `7:11`, `8:12`, `9:12` error "no viable conversion from 'D<long>' / 'E' / 'Meta' to 'int'" (g++ rejects too). `-std=c++11`, `c++17`: clean. Both compat modes |
| bd1 | `struct Meta { int d; }; struct D : Meta { static D& self(); static constexpr int k = sizeof(Meta{self()}); };` (5-line layout) | `4:40: error: no viable conversion from 'D' to 'Meta'`; c++11/17/23 |
| bd3 | bd1's class with `static char take(Meta); static int take(...);` (line 4) `static_assert(sizeof(take({self()})) == 1, "");` (line 5) | `5:30: error: no viable conversion from 'D' to 'Meta'` only (no "variadic" error, no failed assertion) |
| bd5 | `struct D; struct Meta { const D& r; }; struct D : Meta { static D& self(); using T = decltype(Meta{self()}); };`  | `5:27: error: no viable conversion from 'D' to 'Meta'` |
| bd-mix | in `struct D : Meta, Meta2` (`Meta2 { template<class T> Meta2(T&); int d; }`), statics `take(Meta)`, `rt(const Meta&)`, `pt(const Meta*)`, `mp(int D::*)`, `t2(Meta2)` each with a `(...)` rival; `Src { operator D(); }` | clean: `sizeof(pt(&self()))==1`, `sizeof(mp(&Meta::d))==1`, `sizeof(t2(self()))==1` (template ctor), `sizeof(take(Src()))==sizeof(int)`, `!__is_convertible(D&, Meta)`, `!__is_convertible(D&, const Meta&)`, `__is_convertible(D*, Meta*)`. Errors: `decltype(take(self()))` -> "no viable conversion from 'D' to 'Meta'" at `self`; `decltype(rt(self()))` -> "... from 'D' to 'const Meta'" (column: §4) |
| rank | A + `struct Other { Other(const Meta&); }; char f(Meta); int f(Other); D<long>& get(); static_assert(sizeof(::f(::get())) == 1, "");` | clean (main: "call to 'f' is ambiguous") |
| memptr | A + `static_assert(__is_convertible(int Meta::*, int D<unsigned short>::*), ""); int D<int>::* q = &Meta::d;` | clean (main fails both) |
| order pairs | keep every pair of the PR; add first-use-vs-second-use pairs for rank and memptr | same answer both orders |
| no-inst | `template<class T> struct E { typename T::nope x; }; struct M { int d; };` + (a) `int E<long>::* g(); t(int M::*)` (b) `E<long>*` to `E<long>*`, `E<int>&` to `const E<int>&` (c) `M*` to `E<long>*` (d) `Src { operator E<long>&(); }` to `int` (e) `t(M, int)` called with one `E<long>` (f) `M&` to `W` with `W(const E<long>&)` | clean: clang instantiates none of these (g++ instantiates (a)) |
| inst | same prelude: `extern E<long> x; take(M)` called with `x`; `take({x})`; `int M::*` to `int E<int>::*` | hard error in `E<..>` + "requested here" at the argument (`{` for the list), as clang |
Keep as approved: the PR's order-pair tests and `over.match.copy/invalid-class-conversion-recovery.cpp` (strict-diags).
The new being-defined tests assert the error line only (not strict-diags): clang's candidate notes say "cannot
convert argument of incomplete type 'D' to 'const Meta &'" plus "passing argument to parameter here", which kiln
has no diagnostic for (it prints "no known conversion"); that wording is a follow-up, not this package.

## 4. Risks
- Eager instantiation clang does NOT do: none found. Each MUST site completes exactly the class clang's
  `IsDerivedFrom`/`isCompleteType` completes there (probes `no-inst`, `inst`). The base side is never instantiated.
- Instantiation clang DOES and kiln still does not (left alone, kiln stays lazier, no order dependence): the result
  class of a by-value conversion function when the target is not a class (`int i = Src();` with `operator E<long>()`
  is a hard error in clang, clean in g++ and kiln).
- Behaviour change, small: a being-defined derived class no longer binds a base reference OUTSIDE overload
  resolution (`__is_convertible(D&, const Meta&)` in the body is false, as in clang; g++ and main say true). Calls
  already reject it on main (`ref_related` needs a complete class). It is what makes bd1, bd3 and bd5 fail as clang
  does. `static_cast<const Meta&>(self())` in the body stays accepted (cast path): follow-up.
- Recursion: with ics.rs:356 answering "derived" for a being-defined source, the copy/move constructor is viable
  through a temporary and its parameter binding then fails. This terminates only because `ref_ics` under
  `SUPPRESS_UDC` is bad for unrelated classes (clang's "important for breaking recursion" rule); do not weaken it.
- Diagnostics left different (errors either way, not binding): a call with ONE candidate taking `const Meta&`
  says "no matching function for call to 'rt'" (clang: "no viable conversion from 'D' to 'const Meta'"); with a
  rival the text matches but the column is the call's `(` (`19:29`), clang's the argument's begin (`19:25`): fix it
  if the fix is local, else pin kiln's column in the test and report it.
- C++03: `NA a = {x};` for a non-aggregate is accepted in every mode by kiln (clang: "non-aggregate type 'NA' cannot
  be initialized with an initializer list"). Pre-existing, no diagnostic exists: separate row.
- spec/sema-overload.md: rewrite the PR's paragraph to §1 (being-defined, invalid before/after, `complete_derived`)
  and list the sites; spec/sema.md init text gets the C++11 gate.

## 5. Prototype (on the head, worktree deleted; `prototype.diff` and `probes/` beside this file)
Applied: every MUST row except scs.rs:663, the `loc` plumbing (sites that had `Loc::INVALID` kept it), the
ics.rs:979 compat-22 location and step 2's order (the prototype tests INVALID after the attempt): about 40 lines in ics.rs, init.rs, conv/mod.rs, conv/scs.rs, class/construct.rs,
class/ctor_select.rs. Result: C++03 gating, bd1, bd3, bd5, rank, memptr, no-inst and inst match clang 19/22 on the lines
above (c++11/17/23, compat 19 and 22); bd-mix matches except the `19:29` column named in §4. `cargo xtask test
--filter tests/conformance/` on the prototype: clang 22 oracle 9708 passed, 0 failed (PR tests and the approved
golden included); clang 19 oracle 9540 passed, 0 failed. Not run: unit tests, lints, differential, libc++.
