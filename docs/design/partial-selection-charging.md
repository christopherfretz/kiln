# Partial-selection charging: the selection ledger


## 1. Problem

A substitution key (spec/ast.md §18.14) is complete when every dependent name
and every sub-substitution its outcome depends on is accounted for: by a row,
by a delegation edge to another key, or by a counted miss. The selection of a
partial specialization ([temp.spec.partial.match]) is such a dependency: which
partial of a class or variable template is chosen for given arguments can change
when an unrelated namespace-scope declaration is added, and with it the outcome
of every substitution that consumed the specialization.

Selection has its own evidence: each candidate that reaches substitution commits
a `PartialMatch` key (matched, `Failed` or `Rejected`). What is missing is a
reliable link from the *consumer* to that evidence. A consumer can reach a
selection through many syntactic routes:

- a dependent template-id substituted inside the key's scope (fresh selection);
- the same, when the specialization already exists (warm reuse);
- a non-dependent template-id in the pattern, bound once when the pattern was
  parsed, outside every key scope, and reused unchanged by every later
  substitution: in an evaluated operand, an unevaluated operand (`sizeof`,
  `decltype`, `noexcept`, `requires`), a lambda body, a default template
  argument, a return type;
- indirectly: a specialization whose own type or value came from another
  selection (`template<class T> constexpr auto outer = sel<T>;`), a function
  template with a deduced return type, a class with a selected base;
- through a non-template entity: a namespace-scope variable, a function called
  during constant evaluation, an alias, a default member initializer;
- through a scope that commits no key (a successful function template
  deduction).

Charging the consumer by walking the syntax of the consuming expression cannot
converge: every new syntactic form (and every new cache) is a new route, and a
route that is not walked is silently complete. The design below charges by
*event*: the compiler reports that a specialization was obtained, at the one
place where specializations are obtained, and reports where declarations and
instantiations begin and end. Everything else is derived.

## 2. Model

### 2.1 Terms

- **Selection point.** A specialization of a class or variable template for
  which partial-specialization selection ran (the template had at least one
  partial specialization admitted by the argument-shape prefilter).
- **Selection record.** Written once, when selection for a selection point
  completes: the list of candidates whose match opened a `PartialMatch` key
  scope (matched or discarded), as `PartialMatch` identities
  `(partial, canonical arguments)`, and a `gap` flag (§2.6). Candidates rejected
  before any substitution (shape prefilter, structural deduction mismatch)
  are not listed: their rejection is a function of the arguments alone, which
  are part of the identity.
- **Consumption event.** "Declaration `D` was obtained here." Events are
  appended to one append-only **consumption log**. Each event carries `D` and
  a **stamp**: the number of written-reference entries recorded so far.
- **Unit.** Something elaborated once and reused. Three kinds:
  - an **elaboration unit**: one instantiation of a specialization or of a
    member of one (class body, variable declaration, variable initializer,
    function declaration and body, static data member, default member
    initializer, enumeration, exception specification, default function
    argument). Its footprint is a half-open interval of *log positions*: the
    log length when its instantiation frame was pushed and when it was popped.
    A specialization can have several (declaration now, initializer or body
    later).
  - a **lexical unit**: one written declaration. Its footprint is the
    half-open range of *written-reference entries* recorded while it was
    parsed, which the claim of §18.3 already brackets. Template patterns and
    non-template declarations are alike. The range includes nested
    declarations (lambda bodies, local classes).
  - a **pattern region**: the entry ranges §18.14.11 already records for a
    key's pattern (`Args`, `NttpType`, `TtpParams`, `AliasType`, `DefaultArg`,
    `Constraint`, `ReturnType`, `ParamType`, `Noexcept`, `Explicit`). No new
    storage.
- **Root.** A declaration a recording key scope consumed. Each recording scope
  keeps an append-only, deduplicated list of roots.

### 2.2 Events (where the compiler reports)

There are exactly four reporting sites. None of them looks at syntax.

- **E1, the specialization waist.** Every lookup of a specialization by
  `(template, canonical arguments)`, whether it finds an existing one or creates
  a new one, for class, variable and function templates, goes through one
  function, which appends a consumption event for the specialization. No other
  code may query the specialization table. Fresh and warm are the same event.
- **E2, instantiated members.** Mapping a pattern member to its instantiated
  member (a static data member, member function, member class or enumeration of
  a class specialization) appends a consumption event for the member.
- **E3, unit brackets.** Pushing an instantiation frame notes the log length;
  popping a frame of an elaboration-unit kind stores the interval for the
  frame's entity when the log grew. Claiming a declaration's written names
  (§18.3) stores the claimed entry range as that declaration's lexical unit.
- **E4, selection.** When selection for a selection point completes, its
  selection record is stored.

With substitution keys off, every site is one predictable branch and nothing is
allocated.

### 2.3 Charging (what a key scope does with events)

- **R1, in-scope consumption.** When an E1 or E2 event fires while a recording
  key scope is the active caller (the innermost scope still owned by its
  frame, as for discarded attempts today; suspension does not silence this),
  the declaration is appended to that scope's roots. This is O(1): no walk, no
  scan. Events fired in nested real instantiations inside the scope's dynamic
  extent charge the same scope.
- **R2, region replay.** When a recording scope closes, every consumption event
  whose stamp lies in one of the scope's pattern-region entry ranges
  (`lo <= stamp <= hi`, empty ranges excluded; a binary search on the log)
  becomes a root, and so does the entity (and found declaration) of every
  entry in those ranges. This is the binding-time charge: the non-dependent
  parts of the pattern were bound while those entries were recorded, so
  whatever they consumed is in that slice of the log, whatever the syntax.
- **R3, row entities.** The resolved entity of every row the scope recorded is
  a root.
- **R4, resolution at close.** The scope's roots are resolved once, at close,
  by a closure walk with a visited set:
  - for a root that is a selection point: emit one `PartialMatch` delegation
    per identity in its selection record; a `gap` counts one miss;
  - for every root: follow its units. For a specialization: its elaboration
    intervals (each event in the interval is a further root), and the lexical
    units of the pattern it was instantiated from (non-dependent content of the
    pattern is not re-substituted, so it produces no event at instantiation).
    For any other declaration: its lexical units, over all redeclarations. A
    lexical unit contributes the log events whose stamp falls in its entry
    range and the entities of the entries in the range.
  Emitted delegations are ordinary `SubstDelegation` records of kind
  `PartialMatch`: an edge whose target key is missing or has no account is
  already counted as unlinked, so it fails closed without a special case.
- **R5, no charge is dropped.** When a recording scope closes without
  committing a key (a successful `Deduction`, a withheld default, an aborted or
  poisoned run), its roots, including those R2 produced, are appended to the
  enclosing recording scope. A scope that commits a key keeps them; its parent
  has the usual delegation edge to it. A scope in `Skip` mode drops them: the
  committed key already has the account of its first run.
- **R6, cached evidence.** A cached atomic-constraint answer carries the roots
  recorded while it was computed and replays them on a hit, exactly as it
  carries rows, delegations and misses. A pack probe that is rolled back
  truncates the roots with the rest of the scope's buffers.

Resolution is lazy on purpose. A root names a declaration, not its state: a
class specialization that was only named when the pattern was parsed and
completed later, or a function declared before the region and defined after it,
is resolved against what exists when the key closes, which is at least what the
substitution could have used.

### 2.4 Invariants

- **I1, one waist.** A specialization is obtained from a template and arguments
  only through the E1 function. This is enforced by a source-level test, not by
  convention.
- **I2, extent.** Every event is in the log, and its position lies inside the
  bracket of every unit being elaborated at that moment and its stamp inside
  the entry range of every declaration and pattern region being parsed.
- **I3, conservation.** A root recorded on a recording scope is resolved into
  that scope's committed key or moved to the enclosing recording scope (R5).
- **I4, history independence.** A key's selection edges are a function of
  selection records and unit footprints. They do not depend on whether the
  selection ran inside the scope (cold) or before it (warm), nor on which
  internal step a compatibility mode takes: cold, the nested events charge the
  scope directly; warm, the same events are reached through the unit that
  recorded them.
- **I5, fail closed.** Wherever evidence is unavailable the result is a miss
  (§2.6), never silence.
- **I6, off is free.** With keys off: no allocation, one branch per site, no
  change to template semantics. With keys on: no instantiation, lookup or
  diagnostic is added; the ledger only observes.

### 2.5 Why every route is covered

| route | covered by |
|---|---|
| dependent template-id, fresh selection in scope | E1 + R1 (the new specialization is consumed when it is returned; its record exists by then) |
| dependent template-id, specialization already exists | E1 + R1: the same event |
| non-dependent template-id in the pattern, evaluated | E1 at parse, stamp inside the region; R2 |
| the same in `sizeof`, `alignof`, `decltype`, `noexcept`, `requires` | identical: the event does not know the operand kind |
| the same inside a lambda body (generic or not) | the body's entries are inside the region's entry range; R2 |
| a specialization whose type or value comes from another selection (nested variable templates, deduced return types, selected bases), cold | nested events fire inside the scope's extent (R1) or inside the region's stamps (R2) |
| the same, warm | R4 follows the elaboration intervals of the consumed specialization |
| non-dependent content inside a template pattern body (`template<class T> constexpr bool v = impl<X>;` read as `v<T>`) | R4 follows the pattern's lexical unit |
| namespace-scope variable, alias, typedef, function called in constant evaluation, default member initializer | the entity is a root (R2 entry entity, or R3 row entity); R4 follows its lexical unit |
| chains through non-template entities (`c2 = c1`, `g()` calling `h()`) | lexical units contribute entry entities |
| default template argument of a function template, successful deduction | the `Deduction` scope replays its regions (R2) and, committing nothing, hands its roots to its caller (R5) |
| key kinds: `Satisfaction`, `Alias`, `DefaultArg`, `NttpType`, `PartialMatch`, `Deduction`, completed or failed attempt | R2–R5 run in the common close path of every kind |
| key-less concept or alias used as a delegation target | not trivially linked when its region's log slice is non-empty or its entries name a template or specialization (§2.6) |
| class templates | E1 for the class specialization; selection happens at completion, which is either in the scope's extent (R1) or already recorded when the key closes (lazy R4) |

### 2.6 Fallbacks (a miss instead of an edge)

A miss is charged, once per key, when exact edges are not available:

- **Record gap.** A candidate opened a `PartialMatch` scope but no key for its
  identity is committed (poisoned, withheld, diagnosed, image build), or
  selection was ambiguous.
- **Unrecorded selection.** The selection point was selected where keys were
  not recorded (a prefix or module image without keys). The record is derived
  once from the committed `PartialMatch` keys of the template's partials for
  those arguments; an unrecorded origin or an ordinary miss on a compatible
  partial sets `gap`. Derivation is memoized per specialization.
- **Unknown unit.** A consumed declaration was imported without its unit
  footprint.
- **Budget.** The closure walk for one key visits at most a fixed number of
  declarations and emits at most a fixed number of edges. Past either bound
  the walk stops and the key takes one miss. The bounds are tunable constants;
  see §3 for measured sizes.
- **Triviality.** A delegation whose target has no key is linked-trivial only
  when the target's region has no entry needing an account, names no template
  or specialization, and has an empty log slice.

A miss on correct code costs a client precision; a silent omission costs
correctness. Every fallback errs toward the miss.

### 2.7 Stated limits

- A callee reached only through a function pointer or virtual dispatch is
  covered when the callee is named in some reached unit, not otherwise. This
  is the existing boundary for non-templated callee code.
- A cache that can be hit inside a recording scope and whose computation can
  consume a specialization must either be keyed (it then has a delegation
  edge), carry roots (R6), or store the log interval of its computation and
  replay it as roots on a hit. The satisfaction, atomic-constraint, alias and
  deduction caches satisfy this. Any new cache must state which of the three it
  uses.
- Adding an explicit specialization, or the first partial specialization of a
  template that had none, changes selection without touching any existing
  `PartialMatch` key. Those edits are visible to a client through the template
  entity the written entry names; they are outside the ledger.

## 3. Cost

- **Off:** one branch at each of the four sites; a `u32` in the instantiation
  frame.
- **On, per event:** an 8-byte push; if a recording scope is active, a
  duplicate test and a 4-byte push. No walk and no scan at lookup time.
  Selection itself gains one small vector per selection point.
- **On, per key close:** two binary searches per region span, then the closure
  walk, bounded by the budget. The first walk of a lexical unit reads its entry
  range; its deduplicated declaration list is memoized, so the amortized cost
  over a translation unit is linear in the entry table times nesting depth.
- **Memory:** 8 bytes per event; one interval per elaboration that consumed
  anything; one entry range per claimed declaration; one record per selection
  point.

Measured on a translation unit that includes `<ranges>`, `<algorithm>`,
`<vector>`, `<tuple>`, `<string>` and `<map>` from libstdc++ and uses a small
pipeline: about 5,400 consumption events and 1,200 elaboration intervals; 423
committed keys. With an unbounded walk no key loses completeness (404 complete
before and after), the closure of every key fits in about 2,000 declarations,
and `PartialMatch` edges grow from 189 to about 15,000 in total, at most 664 on
one key. With a 256-declaration budget 80 keys fall back to a miss. The default
bounds are therefore set above the measured closure sizes (8,192 declarations,
2,048 edges per key) and tracked by the census.

If edge volume becomes a problem at corpus scale, the footprints can be
persisted as a graph (one node per unit, shared by all keys that reach it)
instead of being flattened per key. The model does not change; only the stored
form of R4's result does.

## 4. Carriage

- **PCH snapshots** carry the log, the unit tables and the selection records
  verbatim; entry ids and declaration ids are stable across the snapshot.
- **Module images** carry, per exported declaration and pattern region, the
  resolved footprint as a list of declaration references, and the selection
  records as `PartialMatch` identities. A reference that cannot be mapped on
  import marks the unit unknown (§2.6).
- **Rollback.** Truncating the entry table clamps the stamps of later events to
  the new length (the log stays monotone and keeps its positions, which
  elaboration intervals index) and drops the lexical units of declarations
  created after the mark.

## 5. Changes to the specification

- `spec/ast.md` §18.14.11: replace the paragraph on variable template partial
  selection with a reference to a new §18.14.13 "Selection ledger" that states
  §2 of this document normatively: terms, the four event sites, rules R1–R6,
  invariants I1–I6, the fallbacks and the limits. Remove the description of
  expression and root-slot walks.
- §18.14.3 (key scopes): add the roots buffer to the scope's buffers, its
  truncation with a pack probe, and rule R5 at close, including for a
  `Deduction` scope that succeeds.
- §18.14.11, delegation records: the triviality rule of §2.6.
- §18.14.5 and §18.10 (carriage and gaps): §4 of this document and the new
  format versions.
- §18.14.7 (cost): §3.
- §18 "what is not recorded": remove variable template partial selection from
  the list of open completeness gaps; add the stated limits of §2.7.
- `spec/sema-templates.md` §4.4 (selecting the pattern): selection reports its
  record (E4); a specialization is obtained only through the waist (I1).

## 6. Test matrix

Common prelude:

```cpp
namespace N { struct X { using tag = int; }; struct Tag {}; /* toggle: void bar(Tag); */ }
template<class T> concept JustBar = requires(T t) { bar(t); };
template<class T> constexpr bool impl = false;
template<class T> requires JustBar<T> constexpr bool impl<T> = true;
template<class T> constexpr char sel = 0;
template<class T> requires JustBar<T> constexpr long sel<T> = 0;
template<class T> constexpr auto outer2 = sel<T>;
template<class T> struct cimpl { static constexpr bool value = false; using type = char; };
template<class T> requires JustBar<T> struct cimpl<T> { static constexpr bool value = true; using type = long; };
template<class T> struct couter : cimpl<T> {};
template<class T> auto gret() { return sel<T>; }
template<class T> struct W { using U = N::Tag; };
#define G sizeof(typename T::tag) > 0 &&
```

Each row is a constraint `template<class T> requires (G <expr>) int f(T); long f(...);`
observed through `decltype(f(N::X{}))` unless stated. For every row, with the
toggle off and on, the observing key must carry a `PartialMatch` edge to the
named template's partial for `<N::Tag>` (or a miss), under both
compatibility modes, and identically when a preceding declaration has already
instantiated the specialization ("warm").

| id | shape | selection reached |
|---|---|---|
| D1 | `impl<N::Tag>` | `impl` |
| D2 | `sizeof(sel<N::Tag>) == sizeof(long)`; same with `alignof`, `noexcept(sel<N::Tag>)`, `requires { requires impl<N::Tag>; }` | `sel` / `impl` |
| D3 | `impl<typename W<T>::U>` (dependent; cold and warm) | `impl` |
| L1 | `[]{ return impl<N::Tag>; }()` | `impl` |
| L2 | `[](auto){ return impl<N::Tag>; }(0)` | `impl` |
| L3 | `sizeof([]{ return sel<N::Tag>; }()) == sizeof(long)` | `sel` |
| T1 | `sizeof(outer2<N::Tag>) == sizeof(long)` | `sel` |
| T2 | `outer2<N::Tag> == 0` (evaluated twin: edge, no longer only a miss) | `sel` |
| T3 | `sizeof(outer2<typename W<T>::U>) == sizeof(long)`, cold and warm | `sel` |
| T4 | `sizeof(gret<N::Tag>()) == sizeof(long)`; dependent twin, cold and warm | `sel` |
| T5 | `template<class T> constexpr typename cimpl<T>::type vt = 0;` then `sizeof(vt<N::Tag>) == sizeof(long)` | `cimpl` |
| P1 | `template<class T> constexpr bool v2 = impl<N::Tag>;` then `v2<T>` | `impl` |
| P2 | `template<class T> constexpr auto v3 = sel<N::Tag>;` then `sizeof(v3<T>)` and `sizeof(v3<int>)` | `sel` |
| P3 | `template<class T> constexpr bool fp() { return impl<N::Tag>; }` then `fp<T>()` | `impl` |
| P4 | `template<class T> struct CP { using ty = decltype(sel<N::Tag>); };` then `sizeof(typename CP<T>::ty)` | `sel` |
| C1 | `cimpl<N::Tag>::value` | `cimpl` |
| C2 | `sizeof(typename cimpl<N::Tag>::type) == sizeof(long)` | `cimpl` |
| C3 | `couter<N::Tag>::value`; dependent twin `couter<typename W<T>::U>::value`, cold and warm | `cimpl` |
| C4 | `using CT = cimpl<N::Tag>;` then `CT::value` | `cimpl` |
| N1 | `constexpr bool cvar = impl<N::Tag>;` then `cvar` | `impl` |
| N2 | `constexpr bool gfn() { return impl<N::Tag>; }` then `gfn()`; same with `gfn` declared before the constraint and defined after it | `impl` |
| N3 | `using AT = decltype(sel<N::Tag>);` then `sizeof(AT) == sizeof(long)` | `sel` |
| N4 | `struct S { bool b = impl<N::Tag>; };` then `S{}.b` | `impl` |
| N5 | `constexpr bool c1 = impl<N::Tag>; constexpr bool c2 = c1;` then `c2`; `constexpr bool h() { return gfn(); }` then `h()` | `impl` |
| M1 | member template of `template<class T> struct C`: `requires (… && impl<T>)`, observed through `C<N::Tag>::m(N::X{})`; twin with `sizeof(outer2<T>)` | `impl` / `sel` |
| M2 | `template<class T> struct H { static constexpr bool get() { return impl<T>; } };` then `H<N::Tag>::get()`, cold and warm: same edges | `impl` |
| M3 | `template<class T> struct H { static constexpr bool v = impl<T>; };` then `H<typename W<T>::U>::v`, warm | `impl` |
| K1 | alias key: `template<class T> using AK = int[sizeof(typename T::tag) + sizeof(outer2<N::Tag>)];` observed on `Alias:AK<N::X>`; twin with a lambda | `sel` / `impl` |
| K2 | default key: `template<class T, class U = int[sizeof(typename T::tag) + sizeof(outer2<N::Tag>)]> struct D {};` observed on `DefaultArg:D<N::X>` | `sel` |
| K3 | `template<class T> concept K0 = impl<N::Tag>;` then `K0<T>`: `Satisfaction:K0` commits with the edge and the caller delegates to it | `impl` |
| K4 | `template<class T> using AL = decltype(sel<T>);` then `sizeof(AL<N::Tag>) == sizeof(long)` | `sel` |
| F1 | `template<class T, int = sizeof(int[impl<T> ? 1 : -1])> void fdef(T); template<class T> concept CD = requires(T t){ fdef(t); };` then `CD<N::Tag>`: the edge is on `Satisfaction:CD<N::Tag>` when deduction fails (through the `Deduction` attempt key) **and when it succeeds** (R5) | `impl` |
| F2 | `template<class T, class U = decltype(sel<N::Tag>), int = sizeof(int[sizeof(U) == sizeof(long) ? 1 : -1])> void fdt(T);` observed on `Satisfaction` of `requires(T t){ fdt(t); }`, both outcomes | `sel` |
| F3 | `namespace N { template<class U> decltype(sel<U>) adl(U); }` observed on a concept with `requires sizeof(adl(t)) == sizeof(long)` | `sel` |
| F4 | `template<class U> decltype(sel<N::Tag>) ndr(U);` then `sizeof(ndr(T{})) == sizeof(long)`, cold and warm | `sel` |
| A1 | two constrained partials both satisfied (ambiguity), read in an unevaluated requirement: edges to both, or a miss | both |
| A2 | SFINAE-selected partial (`template<class T> constexpr long sel2<T, decltype(bar(T{}))> = 0`) in D1, L1, T1 shapes | `sel2` |

Structural tests:

- **History independence.** For D3, T3, T4, C3, M2: the edge set of the
  observing key is equal with and without a preceding warm-up declaration.
- **Conservation.** A unit test closes a recording scope without a key and
  checks its roots arrive on the parent; a `Skip` scope drops them.
- **Record gap.** A matched partial whose `PartialMatch` key is not committed
  charges a miss on the caller.
- **Budget.** A chain longer than the bound yields exactly one miss and stops.
- **Waist.** A test fails when the specialization table is queried outside the
  E1 function.
- **Triviality.** `template<class T> concept Tr = true;` stays linked-trivial;
  `concept K0` above does not.
- **Carriage.** D1, L1, T1, P1, C1 with the prelude in a PCH and in a module
  interface; image and replay dumps agree.
- **Off.** With keys off the ledger tables are empty and reported memory is
  zero; with written references off entirely, output is byte-identical.
- **No per-lookup scan.** A step counter (test hook) bounds the work of 10,000
  repeated reads of one specialization inside one key to O(1) each.
- **Rollback.** A tentative parse that instantiates a specialization and is
  rolled back leaves a monotone log and no lexical unit for a dropped
  declaration.

