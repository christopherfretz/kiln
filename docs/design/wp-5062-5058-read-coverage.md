# Read coverage for namespace-scope declarations and variable initializers in written-ref keys

Design review of WP-5062 (head 3312ffe6df21, "5062 head" below) and WP-5058
(head 11493a9160a9, "5058 head"). Everything marked *measured* was run on debug
binaries of those two heads; everything marked *prototype* was run on a copy of
the 5062 head with the 100-line patch described in section 5. Nothing here was
measured on a tree that contains both packages; statements about the merged tree
are expectations and are marked so.

## 0. Conventions

Prelude for every repro (`SZ` is `int` or `long`; clang 19 and 22 agree on every
flip reported below):

```cpp
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(SZ)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {}; struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; }; // fully recorded control
template <class T> using Ret = decltype(((T *)0)->f());
template <class T> struct Box { T t; using type = T; };
// second prelude, used by the variable-initializer rows
struct D6 : TrB<long>::type {};  struct D6C : TrBC<long>::type {};
struct S  { constexpr operator D6 *() const { return nullptr; } };
struct SC { constexpr operator D6C *() const { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
```

Run: `kiln++ -std=c++20 -fsyntax-only -DSZ={int,long} -fkiln-written-ref-keys
-fkiln-dump-written-refs f.cpp` with `KILN_VERIFY_WRITTEN_REFS=1`.

A row is **open** when the type of the last alias differs between `SZ=int` and
`SZ=long` while every key placed on that line, every key it delegates to and
every key placed under it reads `unaccounted=0` under both values. A row is
**charged** when one of those keys reads `unaccounted=1`. Every repro routes the
read through a key (an alias template over `T`), because a use in non-template
code produces no key and proves nothing.

## 1. Root cause and the invariant

### 1.1 The hypothesis is confirmed

Both packages attach charges at hook sites, and the default at every site
without a hook is "complete". Four independent mechanisms produce that default.
Each review round found one more member of one of these four sets.

1. **A read site with no hook.** The naming probe (`probe_named_extent`) is
   called from the availability diagnostics (`diagnose_deprecated`,
   `diagnose_type_name_use`). Its coverage is the coverage those diagnostics
   need. `act_on_nns_component_use` forwards namespace components only, so a
   typedef or alias named in a nested-name-specifier is never probed.
2. **A read with no holder.** `note_extent_miss` drops the event when
   `extent_holder()` answers `None`, `Blocked` or `Repeat`. In the libstdc++
   C++20 census unit, 19,894 charge events reach that function; 6,442 (32%)
   find no holder and 3,205 (16%) find a blocked one. Not every drop is a
   fail-open, but the code cannot tell which are. Class-template member
   declarations, template-head default arguments, requires-clauses, bodies under
   a written return type and call operators specialized later all read with no
   holder.
3. **A memo that returns a result without its account.** The satisfaction cache
   and the atom cache return the boolean and delegate to a Satisfaction key, but
   the charge taken by the first evaluation is not part of what is replayed
  . The same unit has 2,810 satisfaction-cache hits and 704
   atom-cache hits; 518 and 526 of them return an answer whose first evaluation
   charged a holder outside itself.
4. **A static proof that answers a narrower question.** The proofs
   (`has_dependent_initializer`, `dependent_object_init_unproved`,
   `concrete_init_is_proved`, "a default used as written is the same in every
   specialization", "not instantiated from a template") prove independence from
   the template arguments. They were written when only specializations carried
   bits. They do not ask whether the non-dependent text itself read something
   unrecorded (`if !dependent` returns complete).

### 1.2 Why the rounds do not converge

The extent model of WP-5026 was designed for specializations. A specialization
is reached through a closed set of instantiation points (hooks H1 to H7), and
"reuse equals first use" holds because every reuse passes one of them. WP-5055,
WP-5062 and WP-5058 put bits on non-template entities: classes, namespace-scope
declarations, variables. A non-template entity is reached by *any* name use,
*any* constant evaluation and *any* memo that already holds a result computed
from it. That set is open. A hook list over an open set is a sample, and a
review finds the next element each round.

A second effect hides behind the first: the stated gap boundaries were
enumerations of syntactic positions ("generic lambda at namespace scope"), and
the real boundary is a property of the holder stack (section 4.1). Three rounds
corrected the enumeration without changing its kind.

### 1.3 The missing invariant: charge conservation

> A key reads complete only if every semantic result it consumed was produced
> under a holder, and every charge that holder took reaches the key.

It splits into four conditions. Each has exactly one place in the code where it
can be enforced and one counter that shows whether it holds.

| | Condition | Enforced at | Counter (ratchet to 0) |
|-|-----------|-------------|------------------------|
| T1 | **Holder totality.** No charge event is dropped: it lands in a holder, or on the entity being declared at that moment. | `note_extent_miss` | drops by holder kind |
| T2 | **Name totality.** Every resolution of a name or implicit selection to a declaration consults the declaration's bit. | the written-ref row funnel as an audit; probes stay at the semantic sites | rows whose target has a bit and was not probed |
| T3 | **Memo totality.** Every memo that returns a semantic result replays one taint bit into the current holder. | one wrapper around each memo's compute and hit | tainted hits not replayed |
| T4 | **Proof totality.** A static proof answers only the dependence question. Complete = proof holds AND the bits of the entity and of its pattern are clear. | one function that every proof site calls | (none; structural) |

T1 is the root. T2, T3 and T4 are its consequences for the three ways a result
travels from where it was computed to where it is consumed: by name, by memo,
by proof.

## 2. Escape paths

Status columns: **62** = 5062 head, **58** = 5058 head, **P** = prototype on the
5062 head (section 5; blank where the prototype does not address the class).
"both" = open on both heads.

Reading the 58 column: the 5058 head has no naming probe and no
namespace-declaration extent, so nearly every naming row is open there. That is
the absence of WP-5062, not a defect of WP-5058. The rows that are WP-5058's own
are in 2.4.

### 2.1 Named or used without the hook (T2)

`using GT = Box<TrB<long>::type>; namespace NS { using QGT = Box<TrB<long>::type>; }`

| # | Path | Repro (after the line above) | 62 | 58 | P |
|---|------|------------------------------|----|----|---|
| A1 | nns component | `struct U { GT::type f() const; }; using k = Ret<U>;` | open | open | charged |
| A2 | qualified nns component | `struct U { NS::QGT::type f() const; }; using k = Ret<U>;` | open | open | charged |
| A3 | `typename` + nns | `struct U { typename GT::type f() const; }; using k = Ret<U>;` | open | open | charged |
| A4 | using-declaration, then nns | `namespace N9 { using NS::QGT; } struct U { N9::QGT::type f() const; }; using k = Ret<U>;` | open | open | charged |
| A5 | nns in an expression | `struct U { decltype(GT::type{}) f() const; }; using k = Ret<U>;` | open | open | charged |
| A6 | pointer to member | `struct U { decltype(&GT::t) f() const; }; using k = Ret<U>;` | open | open | charged |
| A7 | nns inside a key's own pattern | `template <class T> using A = decltype((T{}, GT::type{})); using k = A<int>;` | open | open | charged |
| A8 | alias template whose pattern names it in an nns | `template <class U> using NG2 = GT::type; struct U { NG2<int> f() const; }; using k = Ret<U>;` | open | open | charged |
| A9 | closure alias in an nns | `template <class L> struct DT { using type = L; }; using LT = DT<decltype([]() -> bool { return noexcept(W<long>()); })>;` then `LT::type{}()` in a key | open | open | charged |
| A10 | enumeration as a template argument | `enum E9 : Pick<noexcept(W<long>()), char, int>::type {}; template <class U> using A = IC<unsigned long, sizeof(U)>; using k = A<E9>;` | open | open | |
| A11 | name bound before the bit exists | `extern const bool eb; template <class T> using A = IC<bool, eb && sizeof(T)>; constexpr bool eb = noexcept(W<long>()); using k = A<int>;` (same with a static member defined after the pattern) | open | open | |
| A12 | explicit specialization declared by a missed argument | `template <class T> struct X30 { using type = Other; }; template <> struct X30<TrB<long>::type> { using type = Meta; }; template <class U> using A = typename X30<U>::type; using k = A<Meta>;` | open | open | |
| A12v | the same for a variable template | `template <class T> constexpr int v = 2; template <> constexpr int v<TrB<long>::type> = 1; template <class U> using A = IC<int, v<U>>; using k = A<Meta>;` | open under `SZ=int`, charged under `SZ=long` | open | |
| A13 | partial specialization with a missed non-dependent argument | `template <class T, class = Meta> struct P { using type = Other; }; template <class T> struct P<T, TrB<long>::type> { using type = Meta; }; template <class U> using A = typename P<U>::type; using k = A<int>;` | open | open | |

Positions verified **charged on the 5062 head** (not escapes there; all open on
the 5058 head unless noted): type-name; base-specifier; class template-id
argument; functional cast; using-declaration of an alias, a variable, a
function; `p->GT::t`; non-dependent type-name in a key pattern; enumerator of a
scoped enumeration and through `using enum`; alias template as a template
template argument; deduction guide; placement `operator new` selected by a
new-expression; elaborated `enum E`; hidden friend found by ADL (both heads);
member function, static member function, member typedef and data member of a
non-template class through a dependent `U::` (both heads); overloaded functions
reached by ADL, qualified name, address-of, `decltype(fn)`, function-pointer
NTTP, `static_cast` selection, operators (dependent and not), literal operators,
function references, deduction from an address, the `noexcept` operator and the
exception specification through the function type; variables reached by
id-expression, qualified name, pointer and reference NTTP, reference and pointer
chains, aggregate member, copy, a variable template over it, a default function
argument of a function template, an array bound in a class template, a
`noexcept`-specifier, a concept body, `explicit(bool)` and `alignas`.

Class arguments: a non-template class with a missed base, field type,
conversion function or member, passed as a template argument, charges every
reader on both heads, first and later readers alike (derived-to-base, `sizeof`,
`alignof`, `noexcept(U())`, constructibility traits, `__is_base_of`, member
lookup, member access, pointer to member, aggregate initialization in a
requires-expression). Only the enumeration argument (A10) escapes.

### 2.2 Reads with no holder (T1)

`constexpr bool vb = noexcept(W<long>());` is a namespace-scope variable with
the bit. `L0` abbreviates `[]() -> bool { return noexcept(W<long>()); }`.

| # | Path | Repro | 62 | 58 |
|---|------|-------|----|----|
| B1 | class-template static member, non-dependent initializer | `template <class T> struct K { static constexpr bool k = vb; }; template <class T> using A = IC<bool, K<T>::k>; using k = A<int>;` | open | open |
| B2 | class-template enumerator | `template <class T> struct K { enum { k = vb }; }; ... IC<int, K<T>::k>` | open | open |
| B3 | class-template default member initializer | `template <class T> struct K { bool m = vb; }; ... IC<bool, K<T>{}.m>` | open | open |
| B4 | class-template non-type default argument | `template <class T, bool B = vb> struct K { using type = IC<bool, B>; }; ... typename K<T>::type` (also `int N = X(S{}).v`) | open | open |
| B5 | class-template non-dependent base clause | `template <class T> struct K : Pick<vb, Meta, Other>::type {}; ... IC<bool, __is_base_of(Meta, K<T>)>` | open | open |
| B6 | class-template non-dependent member typedef (documented) | `template <class T> struct K { using type = typename Pick<vb, Meta, Other>::type; }; ... typename K<T>::type` | open | open |
| B7 | class-template member function, non-dependent return type (**not** in the documented gap text) | `template <class T> struct C { static TrB<long>::type f(); }; template <class U> using A = decltype(C<U>::f()); using k = A<int>;` | open | open |
| B8 | function-template non-dependent default argument | `template <class T> constexpr bool f(T, bool b = noexcept(W<long>())) { return b; } template <class U> using A = IC<bool, f(U{})>; using k = A<int>;` | open | open |
| B9 | function-template non-dependent requires-clause | `template <class T> requires(noexcept(W<long>())) Meta f(T); Other f(...); template <class U> using A = decltype(f(U{})); using k = A<int>;` (with `requires(vb)`: open under `SZ=int`, charged under `SZ=long` on the 5062 head) | open | open |
| B10 | class-template default type argument naming a missed alias in an nns | `template <class T, class U = GT::type> struct C { using type = U; }; template <class V> using A = typename C<V>::type; using k = A<int>;` | open | open |
| B11 | lambda in a default template argument of a class template, an alias template, a function template | `template <class L = decltype(L0)> struct D { using type = L; }; template <class T> using A = IC<bool, D<>::type{}() && sizeof(T)>; using k = A<int>;` | open | open |
| B12 | lambda in a concept definition | `template <class T> concept C = L0() && sizeof(T) > 0; ... IC<bool, C<T>>` | open | open |
| B13 | lambda in a requires-clause | `template <class T> Meta f(T) requires(L0()); Other f(...); ... decltype(f(T{}))` | open | open |
| B14 | non-template constexpr function body (documented) | `constexpr bool f() { return vb; } template <class T> using A = IC<bool, f() && sizeof(T)>; using k = A<int>;` (also a local `constexpr int loc = X(S{}).v;`) | open | open |
| B15 | class-template static member, non-dependent concept-id | `template <class T> concept Cm = requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1; template <class T> struct K { static constexpr int k = Cm<D6> ? 1 : 2; }; ... IC<int, K<T>::k>` (cold) | open | charged |
| B16 | generic lambda (`L1 = [](auto...) -> bool { return noexcept(W<long>()); }`) whose call operator is specialized outside the declaration that contains the lambda-expression: namespace-scope variable; `static inline` member; member of closure type (`decltype(L1) f;`); member alias; namespace alias of the closure type; closure returned from an inline function; default template argument; concept definition | `inline auto l = L1; template <class T> using A = IC<bool, l() && sizeof(T)>; using k = A<int>;` after one earlier read of the same part | open | open |

B16 charged on the 5062 head when the call is made inside the same declaration:
default function argument, default member initializer, directly in a key
pattern, base clause, enumerator, class-template static member,
`noexcept`-specifier, alias-template argument, nested lambdas, a `constexpr`
variable holding the result, function-pointer conversion, aggregate holding the
closure, init-capture. The non-generic `L0` charges in every position on the
5062 head except B11, B12 and B13.

### 2.3 Memos (T3)

`template <class T> concept Cm = requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1;`
Every row is **charged in the cold order** (the row alone in its unit) and
**open in the warm order** shown. Neither package touches these files, so the
status is that of the common base.

| # | Path | Repro | 62 | 58 | P |
|---|------|-------|----|----|---|
| C1 | satisfaction cache, variable template | `template <class T> constexpr T v1 = Cm<D6> ? 1 : 2;` (first reader), then `template <class T> constexpr T v2 = Cm<D6> ? 1 : 2; template <class T> using A = IC<T, v2<T>>; using k = A<int>;` | open | open | charged |
| C2 | namespace-scope variable | `constexpr int n = Cm<D6> ? 1 : 2; template <class T> using A = IC<int, n + 0 * sizeof(T)>;` | open | open | charged |
| C3 | non-dependent concept-id in a key pattern | `template <class T> using A = IC<int, (Cm<D6> ? 1 : 2) + 0 * sizeof(T)>;` | open | open | charged |
| C4 | **dependent concept-id, second key (no variable involved)** | `template <class T> using A1 = IC<int, Cm<T> ? 1 : 2>; using k1 = A1<D6>; template <class T> using A2 = IC<int, Cm<T> ? 3 : 4>; using k2 = A2<D6>;` (`k1` charged, `k2` open) | open | open | charged |
| C5 | namespace-scope alias | `using T6 = IC<int, Cm<D6> ? 1 : 2>; struct U { T6 f() const; }; using k = Ret<U>;` | open | open | charged |
| C6 | constrained function template, later reader | `template <class T> requires Cm<T> Meta f(T *); Other f(...); template <class T> using A = decltype(f((T *)nullptr)); using k = A<D6>;` (its `sat:` key reads complete) | open | open | charged (on the `sat:` key) |
| C7 | constrained partial specialization | `template <class T> struct P { using type = Other; }; template <Cm T> struct P<T> { using type = Meta; }; ... typename P<T>::type` | open | open | charged (on the `sat:` key) |
| C8 | trait through a constrained constructor | `struct Y { template <class T> requires Cm<T> constexpr Y(T *); }; template <class T> using A = IC<bool, __is_constructible(Y, T *)>; using k = A<D6>;` | open | open | `sat:` key charged but **unplaced** (`unswept:hook`), reader still complete |
| C9 | atom cache, another concept sharing the atom | `template <class T> concept Cm2 = Cm<T> && true; ... IC<int, Cm2<T> ? 1 : 2>` | open | open | charged (delegation) |
| C10 | member typedef of a class template | `template <class T> struct K { using type = IC<int, Cm<T> ? 1 : 2>; }; ... typename K<T>::type` | open | open | charged |

Memos and reuse paths probed and found **sound in both orders on both heads**:
deduction step 1's explicit-argument memo; function template specialization
reuse; variable template specialization reuse; alias template-id reuse and
default template argument reuse and partial specialization selection reuse (all
three link the later reader by delegation to the charged key); deduced return
type; exception specification; default function argument; default member
initializer; member enumerator; constexpr call results; implicit special
members; class template argument deduction; a generic lambda's specialization
used inside a key region. No trait answer is cached.

By inspection only, to audit under the memo package: the explicit-argument memo
keeps a result when its substitution "created no node", arguing that every class
it looked into was already complete. That argument is about values. A hit does
not re-run the completion link (X3) for a complete class that carries a bit. No
probe reproduced a fail-open (the readers were charged through other reads).

### 2.4 Static proofs and missing read scopes (T4), WP-5058's own rows

`constexpr int m = X(S{}).v;` gets the bit on the 5058 head.

| # | Path | Repro | 62 | 58 |
|---|------|-------|----|----|
| D1 | copy | `constexpr int n2 = m; template <class T> using A = IC<int, n2 + 0 * sizeof(T)>; using k = A<int>;` | charged | open |
| D2 | static member reads it | `struct K3 { static constexpr int k = m; }; ... K3::k` | charged | open |
| D3 | variable template over the copy | `template <class T> constexpr T v4 = n2; ... IC<T, v4<T>>` | charged | open |
| D4 | reference | `constexpr const int &r5 = m;` | charged | open |
| D5 | aggregate | `struct Ag { int a; }; constexpr Ag g6{m}; ... g6.a` | charged | open |
| D6 | enumerator from it | `enum { e7 = m };` | charged | open |
| D7 | enumerator initialized by the conversion | `enum { e8 = X(S{}).v };` | charged | open |
| D8 | alias computed by the conversion | `using T9 = IC<int, X(S{}).v>; struct U { T9 f() const; }; using k = Ret<U>;` | charged | open |
| D9 | non-dependent conversion in a key pattern | `template <class T> using A = IC<int, X(S{}).v + 0 * sizeof(T)>;` | charged | open |
| D10 | array bound | `extern char arr[X(S{}).v]; ... sizeof(arr)` | charged | open |
| D11 | default function argument | `constexpr int f(int x = X(S{}).v) { return x; } ... f()` | charged | open |
| D12 | default member initializer, non-template class | `struct K15 { int a = X(S{}).v; }; ... K15{}.a` | charged | open |
| D13 | member lookup through a missed base, in a key pattern | `struct MI { static constexpr int id = 1; }; struct OI { static constexpr int id = 2; }; struct D17 : Pick<noexcept(W<long>()), MI, OI>::type {}; template <class T> using A = IC<int, D17::id + 0 * sizeof(T)>;` | charged | open |
| D14 | type of an `auto` variable | `struct F19 { typename Pick<noexcept(W<long>()), char, long>::type a; }; constexpr auto m20 = F19{}.a; ... sizeof(m20)` | charged | open |
| D15 | member type of a constexpr object | `constexpr F19 f21{}; ... sizeof(f21.a)` | charged | open |
| D16 | class-template non-type default argument | `template <class T, int N = X(S{}).v> struct K27 { static constexpr int k = N; }; ... K27<T>::k` | open | open |

Charged on the 5058 head (its design works there): direct read of `m`; a
dependent conversion in a key region; a `noexcept`-specifier; a variable
initialized by member lookup through a missed base; `sizeof(F19{}.a)` as an
initializer; overload selection by derived-to-base; an out-of-line static
member; an explicit specialization of a variable template; an `inline const`
variable; a dependent conversion in a variable template.

Rows unique to the 5058 head (charged there, complete on the 5062 head): its
conformance rows A2, A3, A4, A5 (dependent object type), A18, A20
(`__is_layout_compatible`, `sizeof` of a missed class inside a variable
template) and B15.

### 2.5 Over-charges found while probing (MED)

Everything below is fully recorded; nothing may charge.
`struct PlainB {}; struct PlainD : PlainB { int x; };`

| # | Namespace-scope declaration | 62 | 58 |
|---|-----------------------------|----|----|
| O1 | `constexpr bool n = noexcept(PlainD());` | **charged** | complete |
| O2 | `constexpr bool n = requires { sizeof(PlainD); };` | **charged** | complete |
| O3 | `constexpr bool n = __is_pointer_interconvertible_base_of(PlainB, PlainD);` | **charged** | complete |
| O4 | `using T9 = IC<bool, __is_layout_compatible(PlainD, PlainD)>;` | **charged** | complete |
| O5 | WP-5058's own controls CA12, CA13, CA19 (`extent-var-init-reads.cpp`) run on the 5062 head | **charged** | complete |

Complete on both heads: `__is_base_of`, `__is_trivially_copyable`,
`__is_constructible`, `sizeof(D6C)`, `X(SC{}).v`, a concept-id, a lambda body
holding a trait.

Cause: on the base these events found no holder and were dropped. WP-5062 gives
the declaration a holder, so the default-deny events written for specialization
extents (the `noexcept` operator on a class, a requires-expression, the
default-charge traits) now land on ordinary non-template code and mark the
declaration, and every key that names it is charged. The library census does
not show it, because library headers have almost no such declarations (section
5). User code has them. O3, O4 and O5 should disappear when WP-5058's trait
classification runs inside WP-5062's declaration extent; that is an expectation
and must be checked on the merged tree. O1 and O2 are WP-5062's own.

## 3. Proposed design and its cost

One rule (charge conservation), four enforcement points, each with a counter.
The three candidates from the review request are evaluated in place.

### 3.1 T2, name totality: probe at the semantic sites, audit at the row funnel

Candidate "one choke point where every name use resolves": the written-ref row
funnel is that point (`push_marked` in sema `written_refs.rs`, `push_spec` in
`written_specs.rs`, `push_token_less` in `written_refs_tokenless.rs`). Every
name use produces a row there, nns components included
(`nns 'GT' -> GT in=U1::f`). It is the right place to **check**, and the wrong
place to **charge**: pending rows are resolved later, under a different holder,
and replays and image builds record rows with no evaluation behind them.

Design:

1. Keep the probes at the semantic sites and add the missing one: in
   `act_on_nns_component_use`, for a `Type` component, walk the typedef sugar
   chain of the written type and call `probe_named_extent` on each typedef or
   alias declaration. The prototype does exactly this in 20 lines and closes A1
   to A9.
2. Add a debug-only audit at the three row funnels, in the style of
   `trait_read_audit`: when a row's target (or the template it is a
   specialization of) has a bit and a holder is open, the target must be in a
   "probed since this holder opened" set. A miss increments a census counter
   that is ratcheted at 0. This converts "is the hook list complete" from a
   review question into a failing test.

Cost, measured with the prototype: libstdc++ C++20 1,620 nns probes, 0 hits, no
key changes, wall 20.0 s before and after, peak memory within noise (162.5 MB
and 162.6 MB). libc++ C++20: 795 probes, 3 hits, no key changes. The probe is
one `is_empty` test when no bit exists and one hash lookup otherwise (62,961
probes in the libstdc++ unit today, 42 hits). The audit is debug-only and costs
nothing in release builds.

### 3.2 T3, memo totality: one taint bit per memo entry

Candidate "caches store and replay read sets": a read *set* is not needed. The
account has one bit per holder, so one bit per memo entry carries everything.

- **Capture.** Around the compute of a memo entry, record whether a charge went
  to a holder that was open before the compute began, or was dropped for lack
  of a holder. A charge to a holder opened inside the compute (an inner key
  scope or entity extent) belongs to that inner entity and does not taint the
  entry. Implementation: a small stack of frames holding the extent-stack and
  key-scope-stack depths at entry; `note_extent_miss` marks every frame for
  which the charged holder is outside.
- **Replay.** On a hit of a tainted entry, charge the current holder once
  (`ExtentSummary`), unless the reader is linked by delegation to a key that
  carries the miss.
- **Link rule.** A charged child key must be reachable from its reader. Row C8
  shows the failure: the `sat:` key of a constrained constructor takes the
  replayed charge, is left unplaced, and the trait's reader stays complete. A
  charged key that cannot be placed or delegated charges its reader directly.
- **Scope.** The satisfaction cache and the atom cache. Every other memo probed
  is sound because its entries are keys or entities that carry their own
  account (2.3).

Cost, measured with the prototype (replay always charges directly; an upper
bound for the delegation-preferring form):

| Unit | Missed leaf keys before | after | Change | Wall | Peak memory |
|------|------------------------|-------|--------|------|-------------|
| libstdc++ C++20 | 670 | 955 | +285 (+280 satisfaction, +5 base-clause) | 20.0 s -> 20.1 s | 162.5 -> 164.0 MB |
| libstdc++ C++23 | 890 | 1,223 | +333 (+327 satisfaction, +6 base-clause) | 23.6 s -> 21.9 s (noise) | 175.6 -> 177.4 MB |
| libc++ C++20 | 201 | 288 | +87 (satisfaction) | 10.2 s both | 111.4 -> 109.5 MB (noise) |

The taint sets hold 369 + 1,011 entries for libstdc++ C++20.

**These are not over-charges in the model's terms. They are F3.** Each of the
285 keys reads complete today only because an earlier evaluation of the same
concept took the charge first; in the cold order each one is charged. The
finding is that F3 is not a corner of variable initializers. It is the common
case for satisfaction keys in real library code, and closing it honestly raises
the missed-key count of the libstdc++ census by 43%. That number has to be
decided on its own, with its own census review, and the precision of the
charges taken inside satisfaction evaluations (requires-expressions charge by
default) becomes the next lever for the downstream refactoring tooling.

### 3.3 T1, holder totality: pattern bits, and a drop ratchet

Candidate "static proofs default to charge unless a read scope ran": rejected in
that form. Section 2.5 shows what happens when a holder appears and the events
are default-deny: ordinary code is charged. The workable form has two parts.

1. **A pattern bit, set at parse, read at instantiation.** WP-5062 already has
   the mechanism for namespace-scope templates: the template's declaration
   extent takes the miss, `link_template_extent` charges the holder that
   declares a specialization, and `charge_key_for_template_extent` charges a
   recording key. Extend the same mechanism to the declarations that read with
   no holder today, one bit per *member declaration* (not per class template;
   a per-class bit would charge every specialization for one member):
   class-template member declarations (B1 to B7, B15), function-template
   default arguments and requires-clauses (B8, B9), template-head default
   arguments (B4, B10, B11), concept definitions (B12), and the call operator
   template of a generic lambda (B16, the planned WP-5089). The bit lives in
   `extent_miss`, keyed by the pattern member's first declaration.
2. **A drop counter.** `note_extent_miss` counts every event it drops, by
   holder kind and by the kind of the declaration being parsed, and the census
   prints it. Today: 6,442 `None` and 3,205 `Blocked` of 19,894 in libstdc++
   C++20; 686 and 1,164 of 6,595 in libc++ C++20. Each pattern-bit package
   removes a class of drops and ratchets the counter down. The counter is also
   the over-charge predictor for part 1: the number of drops per declaration
   kind is the number of charges that kind will add.

Cost: unmeasured for part 1, and it is the part with real over-charge risk
(library class templates are full of non-dependent member initializers). It
must be measured with the drop counter before the first pattern-bit package is
sized. Part 2 costs two integer increments per dropped event.

### 3.4 T4, proof totality: one function

Every "proved complete" answer goes through

```
proved(entity, shape_proof) = shape_proof
    && !bit(first(entity))
    && !bit(first(pattern_of(entity)))      // when instantiated
```

Sites: the three early `Complete` returns of `var_template_init_account`, the
`!has_dependent_initializer` branch, `dependent_object_init_unproved` (the F2
early return), `concrete_init_is_proved`, `part_proved_for_holder`, and the
enumerator, default-member-initializer and "default used as written" proofs.
Cost: one or two hash lookups per proof, skipped while `extent_miss` is empty.
No census change is expected from the conjunction alone, because the bits it
reads are set only by the other three mechanisms.

### 3.5 Rejected alternative

Exposing entity bits to the consumer and letting it close the reachability
itself (instead of pushing charges to readers) would remove T2 and T3 entirely.
It changes the contract of the completeness account, and the reads that connect
a key to an entity through a conversion or an overload set are not in the rows,
so the consumer could not compute the closure. Not proposed.

## 4. Scope of the final rounds, and follow-ups

### 4.1 State coverage as a rule, not as a list

Both packages should describe what they cover by the holder rule, and pin the
boundary with tests on both sides. Proposed wording for the spec:

> A namespace-scope declaration's extent holds every non-dependent read made
> between the start and the end of that declaration, including a closure's
> head and a body whose reads the declaration's type or value depends on. A
> reader is charged where it **names** the declaration (type-name,
> nested-name-specifier component, id-expression, using-declaration, overload
> candidate) inside a key region or inside another declaration extent.
>
> Not held: a non-dependent read made while parsing a template pattern at a
> point that is not itself a namespace-scope declaration head. That is: any
> member declaration of a class template; a function-template default argument
> or requires-clause; a template-head default argument; a concept definition; a
> function body under a written return type; and the body of a call operator
> that is specialized after the declaration containing its lambda-expression
> has ended.

The last clause is the generic-lambda boundary that earlier statements kept
getting wrong: what matters is whether the call operator's specialization is
instantiated while the containing declaration's extent is still open, not where
the lambda is written.

### 4.2 WP-5062, final round

In:

1. The nns probe (3.1 item 1). Pins: A1 to A9 as charged rows.
2. The coverage rule of 4.1 in place of the enumerated gap list.
3. Gap pins (`unaccounted=0` while the value flips), one per row: B1 to B13,
   B16 in each of its eight positions, A10, A11, A12, A12v (both values), A13.
   B7 and B8 to B13 are not in today's gap text and each would be a finding.
4. Over-charge pins or fixes for O1 and O2. They are new with this package.
   The smallest honest step is to pin them as known over-charges; the better
   one is to not raise the default-deny events for a class with no bit when the
   holder is a namespace-declaration extent.

Out: memo replay, pattern bits, the timing probe, the argument-entity probe.

### 4.3 WP-5058, final round

Land it after WP-5062 and on top of it. The two packages overlap: on the 5062
head every row of D1 to D15 is already charged through the declaration extent
and the naming probe.

In:

1. F2 through 3.4 for this package's own sites only: check the variable's bit
   before the `!dependent` early return, and inside an open variable-initializer
   read scope treat a read of a variable or enumerator that carries a bit as a
   missed read (on the merged tree this is the naming probe of WP-5062).
   Pins: D1 to D6 charged.
2. **F3 is not closed here.** A replay limited to variable-initializer scopes
   would fix the literal repro and leave C2 to C10, including C4, which has no
   variable in it. Pin C1 as a gap with the wording "a satisfaction answered
   from the cache charges no reader, on any holder; order-dependent", and close
   the class in follow-up 1. If the round must close F3 itself, the narrow form
   is a replay only when the innermost holder is a variable-initializer read
   scope; its census effect is unmeasured.
3. The merge check: CA12, CA13, CA19 of this package's conformance file, and
   O3 and O4, must read complete on the merged tree. On today's 5062 head they
   are charged.
4. Scope text: this package covers variable initializers. The other
   constant-evaluated positions of non-template code (D7 to D15) are covered by
   WP-5062's declaration extent. Pin D16 and the local-variable form of B14 as
   gaps.

### 4.4 Follow-up packages, in order

1. **Drop ratchet and naming audit.** Count the events `note_extent_miss`
   drops, by holder kind and declaration kind; print them in the census; add
   the debug-only row-funnel audit of 3.1. No behaviour change. Done when the
   census baselines carry the new line and the audit counter is 0 on the
   conformance set. Repro for the audit: A1 with the nns probe removed must
   trip it. This goes first because it turns the exhaustiveness question into
   a number and predicts the cost of package 3.
2. **Memo taint for the satisfaction and atom caches** (3.2). One bit per
   entry, captured for charges that reach a holder outside the compute or no
   holder, replayed on a hit unless the reader delegates to a key that carries
   the miss; a charged key that cannot be placed charges its reader. Audit the
   explicit-argument memo's "no node created" argument for accounts. Expected
   census movement: about +285 missed keys in libstdc++ C++20, +333 in C++23,
   +87 in libc++ C++20, to be reviewed key by key. Repro: C4 (`k2` must read
   `unaccounted=1`), C1, C8.
3. **Pattern bits for generic-lambda call operators** (the planned WP-5089, as
   the pilot of 3.3). A non-dependent read in the body of a generic lambda sets
   the bit on the call operator template; each specialization links it. Makes
   B16 order-independent in all eight positions. Repro: B16 with a primer read.
4. **Pattern bits for template members and template heads.** The same
   mechanism for class-template member declarations, function-template default
   arguments and requires-clauses, template-head default arguments and concept
   definitions. Size it from the drop counter first; one bit per member
   declaration. Repro: B1 to B13, B15, D16.
5. **Read at evaluation time.** A name bound before its declaration gets the
   bit is not caught by a naming-time probe. Probe the variable's bit where
   constant evaluation reads its value. Repro: A11, both forms.
6. **Declaration-matching reads.** An explicit or partial specialization whose
   head has a missed non-dependent argument changes which entity a template-id
   denotes. Put the miss on the primary template, so every selection among
   primary, partial and explicit specializations links it. An enumeration
   passed as a template argument reads its underlying type with no probe: probe
   enumeration arguments when a key scope opens. Repro: A12, A12v, A13, A10.
7. **Constexpr function bodies.** The documented gap. A body extent whose bit
   lands on the function and is read where a call is evaluated. Repro: B14,
   both forms.
8. **Precision of default-deny events under the new holders.** O1 and O2, and
   the charges taken inside satisfaction evaluations that package 2 will
   multiply. Repro: section 2.5.

## 5. Census and over-charge evidence

All runs: debug binaries, `<bits/stdc++.h>` for libstdc++, the census umbrella
headers for libc++, `-fkiln-written-ref-keys -fkiln-dump-written-ref-census`.

**What the two packages cost today.** The tracked baselines show no library key
moved from complete to missed in either package; WP-5062 changed no library
baseline, WP-5058 changed only the extent-charge event counts. Measured here:
both heads report the same 670 missed leaf keys for libstdc++ C++20
(satisfaction 459, alias 103, base-clause 64, default 43, partial 1); wall
21.1 s and 20.8 s, peak memory 160 MB and 163 MB.

**Why the library census cannot see their over-charges.** Of 62,961 naming
probes in the libstdc++ unit, 42 find a bit. Library headers contain almost no
namespace-scope non-template declaration with a missed read, so a library
census measures neither the over-charges of 2.5 nor the benefit of the naming
probes. Both need the conformance controls (2.5) as their gate.

**Prototype.** A copy of the 5062 head with: counters in `note_extent_miss`;
the nns probe of 3.1; the taint capture and replay of 3.2 for both caches
(replay always direct). Switched by an environment variable so that one binary
gives before and after.

| Measure (libstdc++ C++20) | Off | nns probe | memo taint | both |
|---------------------------|-----|-----------|------------|------|
| missed leaf keys | 670 | 670 | 955 | 955 |
| nns probes / hits | 0 | 1,620 / 0 | 0 | 1,620 / 0 |
| tainted satisfaction entries / hits | 361 / 518 | same | 369 / 530 | same |
| tainted atom entries / hits | 711 / 526 | same | 1,011 / 549 | same |
| charge events / dropped, no holder / dropped, blocked | 19,894 / 6,442 / 3,205 | same | 21,529 / 7,059 / 3,231 | same |
| wall, peak memory | 20.0 s, 162.5 MB | 20.0 s, 162.6 MB | 20.1 s, 164.0 MB | 20.0 s, 162.9 MB |

libstdc++ C++23, off and both: 890 and 1,223 missed leaf keys. libc++ C++20:
201, 201 (nns probe: 795 probes, 3 hits) and 288 (memo taint).

Probe rows closed by the prototype: A1 to A9 (nns probe); C1 to C7, C9, C10
(memo taint). Left open by it: C8 (the link rule of 3.2), every row of 2.2, and
A10 to A13.

**Not measured.** The pattern bits of 3.3 part 1; the delegation-preferring
replay; the narrow variable-initializer-only replay; anything on a tree
containing both packages.
