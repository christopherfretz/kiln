# WP-3854: record, replay, compare — lookup under a namespace view

Design review, 2026-11-30. Status: proposal, nothing implemented. Supersedes
`wp_3696.md` (its §2 analysis and §4 rule table stay valid and are not
repeated). Basis: the client's sweep and revisit notes; `wp_3696.md`;
`origin/ext/wp-3848` (`kiln_ast/src/ns_lookup.rs`, spec/ast.md §4.3.1); main
`500007113` (`kiln_sema/src/{lookup,scope}.rs`, `overload/adl.rs`, spec/ast.md
§18); clang++-19 checks of every counterexample in §4 (six files, listed
there). Nothing was built or measured: sizes are estimates and say so.

Decisions already taken and built in (operator, 11-30):
- recording is a separate opt-in sub-option (old Q1); dense columns first,
  run-length forms only if package 1 measures more than about +50 % on the
  table (old Q2);
- every costly recording or query is gated by a caller-selected option or
  parameter, each capability on its own switch, off costs nothing;
- **never an approximation**: where kiln cannot answer exactly the contract
  is `Unanswerable(reason)`. Old Q9 is decided that way (`LateImport`).

## 1. Verdict

**Adopt with changes.** Record-replay-compare is the right shape: it puts
the sequencing of [basic.lookup] in kiln, it compares by `DeclId`, and it is
the only shape with ground truth on both sides (kiln's own rows for the
empty view, the post-image parse for a real one). Five changes are needed
before it is a contract:

1. **The view must state edits, not consequences.** A view lists which
   written declarations and openings move and how declarative names are
   respelled. Everything lookup derives from that (using-declaration sets,
   inline sets, directive closures and their join namespaces, ADL associated
   namespaces, coupled declarations) is recomputed by kiln under the view or
   refused. WP-3848's review found the first instance (a using-declaration's
   set frozen at the unit's shadows gave a false "same"); §3.3 lists the
   whole class. The proposal's `retarget(directive, namespace)` is a
   consequence stated by the client; it becomes `respell(site, spelling)`.
2. **Overload contract 1 is false as a per-site statement** (§4, five
   counterexamples, all checked). What kiln can state is one program-level
   theorem with listed premises, plus contract 2 as a per-step corollary
   under the same premises. One premise needs data nobody records today:
   lookups in discarded substitutions (§3.1 "ledger").
3. **Found sets are not compared by first declaration alone.** An
   `extern "C"` function declared in two namespaces is one entity with two
   default-argument sets; which declaration lookup found matters. The
   comparison is kiln's (§3.5), so `relookup` returns a verdict.
4. **Time.** The watermark is exact only for a view that keeps every
   declaration at its place in translation order. That is a stated field of
   the view; anything else is `Unanswerable(OrderChanged)`.
5. **One walk** (§2): accepted, with a narrower seam than "two scope
   sources".

## 2. One walk or a replay walk

What unqualified lookup reads today (`kiln_sema/src/lookup.rs`, 1,493 lines):
`lookup_name_walk` reads the scope stack (`ScopeStack`, with its walk index),
two pseudo-scopes held outside the stack (`prototype_params`, `lambdas`), the
`Ast` tables (`lookup_local`, `using_directives`), `self.ctx`,
`inst.stack.is_empty()`, C mode and module visibility. ADL
(`overload/adl.rs`) reads `ctx()` chains, `inline_children` and the tables.
Churn: 37 commits touched `lookup.rs` in November, 12 touched `adl.rs`.

### Option A: one walk, two worlds (recommended)

The rules are written once, as methods of a context struct
`LookupCx<'a, W: World>` instead of `Sema`. `Sema` builds one per lookup
(a few references; static dispatch, the live world is a zero-sized adapter).
The replay builds one from a frozen chain and a view.

- **Scope side: no generics.** The replay rebuilds sema's own `ScopeStack`
  from the frozen nodes (`From<Vec<Scope>>` exists), admitting only local
  rows below the mark. `lookup_in_block_scope`, `block_scope_set`,
  `prefer_valid_local` and `Scope::find` run unchanged on real `Scope`s.
  A namespace scope of the rebuilt stack holds no namespace id: the walk asks
  the world which namespace level `i` is.
- **The seam (`World`)**, three groups, all `#[inline]` for the live world:
  1. pseudo-scopes: `proto_param(depth, name)`, `init_captures(depth, name)`,
     `has_pseudo()`;
  2. table reads: `entries(scope, name, out)` for a namespace or class level
     (live: `lookup_local`; frozen: as-of admission plus the view overlay),
     `admits(decl)` inside `filter` (live: `module_visible_redecl`);
  3. namespace topology: `type Ns`, `level_ns(i, entity)`, `parent(ns)`,
     `is_inline(ns)`, `inline_children(ns)`, `directives(ns, out)`,
     `home(decl)` (the scope `filter` matches for tag hiding, and ADL's
     innermost namespace).
- **Sema functions that change** (moved to `LookupCx`, bodies kept):
  `accept`, `filter`, `lookup_name_walk`, `lookup_operator_name_walk`,
  `lookup_in_block_scope`, `block_scope_set`, `prefer_valid_local`,
  `own_template_param_outside`, `visible_using_directives`,
  `common_namespace`, `encloses` (walk use), `lookup_in_class_unqual`,
  `lookup_in_class_with`, `class_hit`, `class_leaves`, `remove_dominated`,
  `is_dependent_base`; in `adl.rs` `innermost_namespace`, `assoc_namespace`
  and the per-namespace search of `adl_lookup_explained`;
  `lookup_qualified_walk` already shares `walk_closure` and takes the seam
  for its table reads. About 17 functions, about 800 lines moved, behaviour
  unchanged. `Sema`'s public lookup entry points keep their signatures.
- **Hot-path risk, time.** Static dispatch only; no `dyn`, no branch added
  to the live instance. The risk is lost inlining across the new struct
  boundary. Gate (package 2, lands alone, no feature attached): tracked
  memory byte-identical; `note_search_steps` counters identical; FE time
  within noise (five interleaved rounds, `<bits/stdc++.h>` and
  `SemaExpr.cpp`, medians within 1 %); binary size delta reported.
- **Hot-path risk, regressions.** A mechanical move of the most-exercised
  code in the compiler: full CI, both oracle lanes, libc++ and the OSS gate
  all run through it. A wrong move fails loudly and bisects to one PR.
- **Drift.** None in the rules: a fix to sema's walk is a fix to the replay.
  What can still differ is data fidelity (a frozen chain or an as-of table
  that is not what sema saw). Detected three ways: the whole-corpus
  empty-view self-check; the per-query guard of §3.5 (a site whose empty-view
  replay does not reproduce its row answers `Unreproduced`, so residual
  infidelity fails closed); the view oracle of package 4.
- **Effort.** Package 2 (M) for the move; the replay package is then smaller
  (rebuild, as-of, world), M rather than L.

### Option B: a separate replay walk (old recommendation)

A port of the same 17 functions onto `&Ast` plus nodes, sharing only
`accept`/`filter`.

- Hot path: untouched. That is its one advantage.
- Drift: every one of those 37 commits a month must be made twice. The
  empty-view self-check finds a missed one only on shapes the corpus has.
  **Under a non-empty view kiln has no ground truth at all**: a drifted rule
  shows first as a wrong answer at the client. The per-query guard narrows
  this (the written name must reproduce) but does not cover `lookup_as` of
  another name or view-only paths.
- Effort: L for the port, plus a standing cost per lookup fix.

### Recommendation

**One walk (A).** The client's contract is "the replay equals what the
post-image parse records"; with A that holds by construction once the world
is right, with B it holds by testing. The cost is one behaviour-neutral PR
on the hot path with a measurable gate. Fallback, stated now: if package 2
cannot meet the time gate in two attempts, ship B with the §3.5 guard and
record the debt.

Operator one-liner: *"A: one walk"* or *"B: separate walk"*.

## 3. The contract

### 3.1 What is recorded

Three switches under `ParseOptions::written_refs` (each implies the table;
off: no allocation, tracked memory byte-identical, one already-present
branch per recording site):

| switch | data | size (estimate) | enables |
|---|---|---|---|
| `lookup_contexts` | per main row `ctx_node: u32`, `ctx_mark: u32` (dense; run tables only past the agreed budget); `ScopeNode` 16 B (`parent`, `entity`, `ctx`, `kind`, `flags`); `LocalRow` 12 B; a directive index `ns -> [(directive, nominated)]` built when the parse ends; a sparse `(node, mark)` row for token-less selections whose role runs an unqualified lookup | 8 B per reference, +12-16 B per scope holding a reference, +12 B per local name; about +3 MB on `<bits/stdc++.h>` (151 MB on-profile) | unqualified and as-of qualified replay; `lookup_as` |
| `adl_contexts` | on each `AdlSet`: the bringers that are neither class nor enumeration (a template template argument's template) and a flag `FROM_OVERLOAD_SET`; per ADL-performing row (main, per-specialization, token-less) `adl_mark: u32` in the existing sparse side rows | 4 B per ADL row (505 of 204,820 rows on `<bits/stdc++.h>`, 4,452 of 345,918 on `SemaExpr.cpp`) | ADL replay under a view |
| `lookup_ledger` | one row per distinct `(name, AdlSetId, found-set id)` of every argument-dependent lookup kiln ran, including those in substitutions that were discarded (SFINAE, constraint checks, speculative captures): `min_mark`, `max_mark` | 20 B per distinct triple; bounded by the ADL rows above times the searched names | the completeness premise of §4 |

Rules for the record:

- **The mark is taken where the lookup runs**, in the call that runs
  `lookup_name`, not where the entry is built. A row whose lookup-time mark
  is not available has no context and answers `NoContext`. (This tightens
  `wp_3696.md` §3.2, which let the self-check absorb the difference; under
  the no-approximation rule it may not.)
- A namespace `ScopeNode` records the entity sema's scope holds (the
  opening), and every node the `ctx` current when it was numbered.
- Nodes are numbered lazily (`wp_3696.md` §3.2); a scope that never holds a
  reference costs nothing.
- No found set is stored for non-dependent rows: the pre set is the
  empty-view replay, computed at query time and checked against the row.
- WP-3849's per-name ADL found sets are the ADL ground truth; nothing is
  recorded twice.

### 3.2 `NsView`

```rust
pub enum NsRef { Real(DeclId), New(u32) }            // as WP-3848
pub struct NewNs { pub parent: NsRef, pub name: Symbol, pub inline: bool }

/// Edits, never consequences. `Default` is the empty view.
pub struct NsView<'a> {
    /// Namespaces the post-image has and the unit lacks.
    pub new_ns: &'a [NewNs],
    /// A whole namespace (all openings, identity kept) under a new parent.
    pub rehome_ns: &'a [(DeclId, NsRef)],
    /// A written namespace-scope declaration, or ONE namespace opening,
    /// now lexically in that namespace, at its place in translation order.
    pub moves: &'a [(DeclId, NsRef)],
    /// Declarations whose text the edit deletes.
    pub remove: &'a [DeclId],
    /// New text for the name of a using-directive, a namespace alias's
    /// target or a namespace-qualified using-declarator.
    pub respell: &'a [(WrittenRefId, Spelling<'a>)],
    /// The edit keeps every kept declaration at its translation position.
    pub order: ViewOrder,                           // InPlace | Reordered
}
pub struct Spelling<'a> { pub global: bool, pub path: &'a [Symbol], pub name: DeclName }
```

- `moves` of a non-namespace declaration moves that declaration. kiln then
  requires every declaration of the entity to end in one namespace
  (`ViewError::SplitEntity` otherwise). Exempt: namespaces, and entities
  with C language linkage (one entity, a home per declaration; removal and
  moves are per namespace, as the WP-3848 fix does).
- `moves` of an opening `O` to `T` moves its direct members. A nested
  opening of `X::n` inside it becomes an opening of whatever `n` names in
  `T` under the view by the rule a namespace header follows
  ([namespace.def.general]: `T`'s own set and its inline namespace set):
  a real namespace, a `new_ns` entry, or `X::n` re-homed.
  `ViewError::NoNamespace { parent, name }` when nothing does,
  `InlineMismatch` when the opening's written `inline` contradicts it.
- Out-of-line definitions (`void legacy::C::f() {}`) are never listed: they
  follow their entity. Their qualifier is a written reference like any other.
- `respell` replaces what the proposal called retargeting. kiln resolves the
  spelling at that site under the view and derives the nominated namespace,
  the alias target or the using-declaration's set. The client never asserts
  what a name denotes.
- Not in version 1: declarations the edit writes that the unit does not
  have (a forwarding `using namespace acme;` left behind). They have no
  recorded position. Client question 2.

**Migration from WP-3848.** `NsCounterfactual { new_ns, rehome_ns, add,
remove }` maps one to one: an `(ns, d)` of `add` whose `d` is in `remove`
is `moves (d, ns)`; other `remove`s stay; an `add` with no `remove` (the
same `DeclId` in two namespaces) is no longer expressible and was the
source of half-moves. #1020 is unreleased (the 1.4.0 RC is #1019), so
package 4 renames the type in place with no shim. `View` in `ns_lookup.rs`
(`parent`, `is_inline`, `inline_set`, `removed`, `own_set`, `edges`) is the
frozen world's topology and table half, gaining the mark;
`lookup_in_namespace` becomes the qualified step at the end-of-unit mark and
keeps working with no switch on; `resolve_ns_path` is the path step of
`lookup_as`; `ns_closure` is unchanged.

**Validation.** `Replay::new(ast, &view) -> Result<Replay, ViewError>`.
`ViewError` (exhaustive): `BadIndex`, `Cycle`, `NotNamespaceScope(decl)`,
`SplitEntity`, `CoupledListed { decl, anchor }` (a derived mover listed
against its anchor, §3.3 D6-D7), `NoNamespace`, `AmbiguousNamespace`,
`InlineMismatch`, `LinkageChange(decl)` (into or out of an unnamed
namespace: the entity's linkage changes, which no lookup shows),
`Reserved(ns)` (the view touches `std` or a global name the compiler looks
up itself: `operator new`, `std::initializer_list`, `std::tuple_size`, the
coroutine and comparison types), `BadRespell(site)`. A `Reordered` view is not an error: end-of-unit
qualified lookups still answer; every position-dependent step answers
`OrderChanged`.

### 3.3 The derived-set rule

**Every set that lookup derives from namespace structure is either
recomputed under the view, in declaration order, or the answers that would
read it are `Unanswerable`. No derived set is ever read from the unit's
tables under a non-empty view.** The list:

| | derived set | under a view |
|---|---|---|
| D1 | a using-declaration's shadows (namespace, block and class scope, when the declarator names a namespace member) | the as-of qualified lookup of its declarator (respelled or as written) under the view, at its own mark; gained targets are reported with the using-declaration as `found` |
| D2 | inline namespace sets (`VIA_INLINE` entries, `inline_children`) | recomputed from `parent`/`is_inline` under the view |
| D3 | using-directive closures, and per directive the join namespace of [namespace.udir]/2 (nearest namespace enclosing both the directive and the nominated namespace) | recomputed; a move of either side shifts the join (check `c6`: hidden before, ambiguous after) |
| D4 | an unnamed namespace's implicit directive | moves with the opening |
| D5 | a namespace alias's target, a directive's nominated namespace | replay of the declaration's own name (respelled or as written) |
| D6 | members visible through a transparent holder: unscoped enumerators, anonymous-union members, members of `extern "C"` and `export` blocks | move with the holder; listing one separately is `CoupledListed` |
| D7 | declarations whose namespace comes from an anchor: a friend first declared in a class, a block-scope `extern` declaration, a class an elaborated-type-specifier declares | move with the anchor |
| D8 | ADL associated namespaces and their inline closure | recomputed from the recorded classes, enumerations and bringers |
| D9 | the associated set of a call with an overload-set or template-id argument (it depends on that name's found set) | `Unanswerable(AssocFromOverloadSet)` under a non-empty view |
| D10 | the namespace levels of a site's own chain | the view's chain of the site's owner (below) |
| D11 | tag hiding ("declared in the same scope", `filter`) | decided with `World::home` (check `c5`: hidden before, ambiguous after) |

Declarative sets (D1, D5) are resolved once per `Replay`, in declaration
order; the watermark makes that well founded (a declaration's own lookup
reads only earlier ones). One that does not resolve to something valid (a
using-declarator that names nothing, an ambiguous namespace name) is
*broken*: every site whose walk reads it answers `DependsOn(decl)`.

**D10, the chain of a position inside a mover** (the client's revisit ask
8). Local and class levels are the frozen nodes, untouched by any view. At
the first namespace node the walk continues along `World::parent` from the
view's home of the site's *owner*: the entity of the outermost non-namespace
node, lifted through `ctx` to a namespace member; for a chain with no such
node, the row's `enclosing` lifted the same way. Under the empty view this
must reproduce the recorded namespace nodes; that is part of the
self-check, and a site where it does not answers `ChainNotDerivable`.

### 3.4 Queries

```rust
impl<'a> Replay<'a> {            // Send + Sync; a pure function of (&Ast, view)
    pub fn new(ast: &'a Ast, view: &'a NsView<'a>) -> Result<Self, ViewError>;
    /// Replays every lookup step kiln recorded at `site`.
    pub fn relookup(&self, site: Site) -> Relookup;
    /// What `spelling` would find at `site`; the lookup kind follows the
    /// row's role (kiln's table, not the caller's choice).
    pub fn lookup_as(&self, site: WrittenRefId, spelling: &Spelling) -> Relookup;
    /// Every site of the unit with its answer: rows, per-specialization
    /// rows, token-less rows, ledger rows.
    pub fn relookup_all(&self) -> impl Iterator<Item = (Site, Relookup)> + '_;
    /// For each mover: declarations of its name its new namespace already
    /// holds, classified (package 7).
    pub fn collisions(&self) -> Vec<Collision>;
}
pub enum Site { Ref(WrittenRefId), Spec(SpecRefId), TokenLess(u32), Ledger(u32) }

pub struct Relookup { pub verdict: Verdict, pub steps: Vec<Step>, pub open: Open }
pub enum Verdict {
    Same,
    Differs { selection: Selection },      // lost/gained are per step
    Unanswerable(Why),
}
pub enum Selection { Kept, Unknown }        // §4 contract 2, evaluated by kiln
pub struct Step {
    pub name: DeclName,                     // one per searched name (WP-3849)
    pub phase: Phase,                       // Ordinary | Qualified | Adl
    pub pre: Vec<Found>, pub post: Vec<Found>,
    pub lost: Vec<Found>, pub gained: Vec<Found>,
    pub level: Option<ScopeInfo>,           // stop scope, pre and post
    pub adl_applies: (bool, bool),          // pre, post
    pub category: (NameCategory, NameCategory),
}
pub struct Found { pub decl: NsRef, pub as_of: Option<DeclId>, pub found: Option<DeclId>, pub via: Via }
bitflags Open { ADL_AT_INSTANTIATION, DEPENDENT_BASE, UNKNOWN_SPECIALIZATION }
```

- A site is a row. A qualified name's site is its last name; kiln reads the
  written chain from `qualifier` and resolves it under the view. Each
  component is also its own site.
- Member lookups and class-qualified lookups are invariant under any
  `NsView` (classes keep identity and members): they answer `Same` with no
  steps. The spec states this.
- `open` says what no replay can know: ADL of a dependent call in
  instantiations nobody made, a skipped dependent base, a member of an
  unknown specialization. It is not a verdict; the client's rule for
  dependent names (equal sets, never subsets) reads it.
- `lookup_as` compares with what the row found before, by §3.5. An
  unqualified respelling of a call that was qualified would switch ADL on
  with an associated set nobody recorded: `AdlNotRecorded`.

### 3.5 Comparison and the guard

- `pre` is the replay under the empty view, `post` under the view; one
  function, two worlds.
- **Guard.** Before answering, `pre` is checked against the row: it contains
  `entity` with the same `found` and directive; for a dependent entry it
  equals the §18.12 set; for an ADL step it equals WP-3849's recorded set.
  A mismatch answers `Unreproduced`. Cost: none beyond the `pre` replay the
  verdict needs anyway.
- **Element identity** is (entity, using-shadow or using-declaration found
  through), plus the declaration's home under the view for entities one can
  declare in more than one namespace (C language linkage: default arguments
  are per declaration scope, [dcl.fct.default]/4; check `c3`). Namespaces
  compare as `NsRef`; mapping an old root to a `New` one is the client's
  rule, not kiln's.
- `Same` means every step's sets are equal, `adl_applies` and `category`
  unchanged. A changed route alone (another directive, another inline path)
  is reported on `Found::via` and does not make `Differs`.

### 3.6 `Unanswerable` reasons (exhaustive)

| reason | when |
|---|---|
| `Off(switch)` | the unit was parsed without the switch this step needs |
| `NoContext` | the row was made without a lookup, or without a lookup-time mark |
| `Imported` | the row came from a module image or a PCH snapshot |
| `LateImport` | the site's mark precedes a later `import` (visibility as of the position is not tracked; operator decision) |
| `ErrorUnit` | the unit has errors (recovery rules are outside the self-check) |
| `Unresolved` | the row is `UNRESOLVED` |
| `Unreproduced` | the guard failed |
| `ChainNotDerivable` | D10 does not reproduce the recorded chain |
| `DependsOn(decl)` | the walk read a broken declarative set (D1, D5) |
| `OrderChanged` | `view.order` is `Reordered` |
| `AssocFromOverloadSet` | D9 |
| `AdlNotRecorded` | `lookup_as` needs an associated set that was never computed |
| `SpellingUnsupported` | a spelling with template arguments, `decltype`, a conversion-function-id or a dependent component |
| `Limit` | a chain or closure bound was hit |

Not reasons, by design: "overload outcome unknown" is `Differs { selection:
Unknown }`; "nobody instantiated this" is `open`; a parse that would differ
is visible as a changed `category` and is settled by the post-image parse.

## 4. The two overload-stability contracts

Checks: `docs/design/replay/c1.cpp` to `c6.cpp`,
clang++-19 `-std=c++20 -fsyntax-only`, each in a pre and a post form. They
become conformance inputs of package 6.

### 4.1 Contract 1 as proposed is false

"Equal found sets per searched name with the same arguments give the same
selection."

| | counterexample | why | checked |
|---|---|---|---|
| a | `template<class T> auto f(T t, int) -> decltype(g(t), char()); template<class T> long f(T, long); f(legacy::A{}, 0)`, `g` declared in `acme`, the edit moves `A` into `acme` | the found set of `f` is equal and the argument is the same entity. Before, `g(t)` fails in substitution and the second `f` is chosen; after, ADL finds `acme::g`, the first is viable and wins. **The failing lookup left no row**: §18.9.3 and §18.15.1 drop rows of a discarded substitution | `c1`: both forms compile, the selection flips |
| b | the same through a constraint (`requires { g(t); }`), a default template argument, a deduced return type or a default argument of a template | all are lookups nested in overload resolution | reasoning |
| c | `using legacy::f; f(0L);` at block scope, respelled `using acme::f;` where `acme` has another `f` | the set of the call's name is "the shadows", equal as `DeclId`s unless D1 is recomputed | `c2`: selection flips |
| d | `a != b` with only `operator!=` compared | rewritten candidates; fixed by "per searched name" (WP-3849), which the proposal already has | the client's own repro |
| e | `extern "C" int cf(int = 1)` in `a`, `extern "C" int cf(int)` in `b`; lookup finds the other declaration of the same entity | default arguments per declaration scope | `c3`: `b::cf()` is an error |

Not counterexamples: conversion functions and converting constructors
(class members, invariant under an `NsView`; when they are templates with a
nested lookup they are case b); deleted functions (selection is unchanged,
and the pre-image compiled); partial ordering, constraint subsumption and
ranking of conversion sequences (pairwise, between candidates of the set);
built-in candidates (operand types only); the order of the set.

### 4.2 Contract 2 is true per step, with one caveat

"Non-dependent call, post set a subset of the pre set, selected function
still in it: same selection." Every rule of [over.match.best] is pairwise or
per candidate, so the best of a set stays best in a subset that contains
it. Exact preconditions, which kiln evaluates to give `Selection::Kept`:

1. the site is not `DEPENDENT` and the pre-image resolved it;
2. for every searched name, post (ordinary and ADL together) is a subset of
   pre, and `adl_applies` is unchanged (losing the non-function that
   suppressed ADL is not a subset: it adds the ADL set);
3. the selected function, and the using-shadow it was found through, are
   in post;
4. `category` is unchanged (losing the only template named `f` changes how
   `f<` parses).

It also covers an address of an overload set ([over.over]).

**Caveat, checked (`c4`).** A dropped candidate may have been the only
reason a class template was instantiated at that point (to test a
conversion to its parameter type). `friend auto h(T) { return 1; }` in that
template is then never defined, and a later `h(B{})` is "used before it is
defined". The selection at the call is the same; the program is not.
`Kept` therefore speaks for the selection at that step only.

### 4.3 What kiln can promise

**Theorem (replay soundness), spec text for package 6.** Let the view be
valid (`Replay::new` succeeds), `collisions()` report no redeclaration or
conflict, and every site of `relookup_all` (rows, per-specialization rows,
token-less rows and ledger rows) answer `Same`. Then kiln's translation of
the post-image runs the same lookups with the same results as the
pre-image, so every written-reference row, selection and instantiation is
the same up to the view's own mapping. Argument: induction over translation
order; the first lookup to differ would be a recorded one.

Premises that carry it, each tested rather than assumed:

- **Completeness of the record**: every view-sensitive lookup has a site.
  Written names and operators: rows. Compiler-initiated lookups: token-less
  rows. ADL in discarded substitutions: the ledger (without
  `lookup_ledger`, case a is outside the theorem and the spec says so).
  Redeclaration matching, friend target scopes, deduction-guide and
  specialization scopes: `collisions()` and `ViewError`. Compiler lookups
  into `std`: `ViewError::Reserved`.
- **Instantiation is driven by bound pattern nodes**, so an instantiation
  repeats no unqualified lookup; only ADL runs there (§18.9.1).

**Corollary (contract 2).** If every site answers `Same` or `Differs {
selection: Kept }`, every selection is the same, and the only possible
difference is an instantiation that only dropped candidates required
(§4.2 caveat). kiln cannot exclude that statically; the post-image parse
can.

**Per-site promise, the only one kiln makes without the others:** a
`Same` at one site says that site's lookups find the same declarations.
It says nothing about selection unless the theorem's other sites hold.
Contract 1 in the proposal's words is not stated anywhere.

## 5. Composition

- **WP-3848** (#1020, built): the seed. Its `View` becomes the frozen
  world; its three functions keep working at the end-of-unit mark with no
  recording switch. Its review fixes (using-declaration sets recomputed,
  typed errors for half-moves, removal per namespace) are D1, `ViewError`
  and the C-linkage rule here; package 4 must not regress them. The type
  rename is package 4.
- **WP-3849** (running): its searched names are the `Step`s of an operator
  site, its `adl_applies` the flag of a named call, its per-name ADL found
  sets the guard's ground truth for ADL. Two additions it does not have, in
  package 1 so as not to disturb it: bringers and `FROM_OVERLOAD_SET` on
  `AdlSet` (also the sweep's M18 attribution ask), and `adl_mark`. Package 1
  starts from its merged head.
- **WP-3850** (running): per-opening header shape is textual and
  orthogonal. One join: an opening's `DeclId` is the handle `moves` takes,
  and its written `inline` feeds `InlineMismatch`.
- **Revisit asks.** 1 (absent destination): `new_ns`, done in 3848. 4
  (found-in scope per member; directive-to-row link; identifier symbol):
  the first two are `Step::level` and `Found::via`; the symbol is
  `WrittenRefs::name(id) -> DeclName`, added in package 3. 5 (closure
  enumeration): `ns_closure`. 6 (named ADL): 3849. **8 (WP-3696 taking the
  view, chain inside a mover): this design, D10.** The revisit's
  `postworld` door maps to one `Replay` per unit; its `unqualified_at(row,
  name)` is `lookup_as`. Its K1 arm ("inputs unchanged, keep") needs no
  theorem of its own: it is `relookup` answering `Same`.
- **The sweep's M10 S5** (does a mover redeclare, overload or conflict in
  its destination): `collisions()`, package 7.
- **WP-3696's API** (`lookup_levels`, `visible_at`, `scopes`) is not
  dropped: they are the empty-view form of the same walk and fall out of
  package 3 for the rename client. `Position::Loc` is dropped (a location
  is not a site; no best-guess mapping).

## 6. Package plan

| # | package | content | exit criteria | needs | size |
|---|---|---|---|---|---|
| 1 | Record | the three switches of §3.1; lazy nodes, rows, lookup-time marks; directive index; bringers, `adl_mark`; ledger; truncation and rollback; `Ast::memory()` rows; a chain dump; spec | each switch off: tracked memory byte-identical and time within noise on `<bits/stdc++.h>` and one LLVM unit; each on: bytes per reference reported, `lookup_contexts` at most +50 % on the table or the run-length form; chain dump tests for every scope kind; 0 rows with a record-time mark | WP-3849 merged | M |
| 2 | One walk | `LookupCx<W: World>`; the 17 functions of §2 moved; live world only; no behaviour change | `cargo xtask ci` and both oracle lanes green; search-step counters identical; FE time medians within 1 % (five interleaved rounds, two inputs); tracked memory byte-identical | none; lands after the 1.4.0 tag | M |
| 3 | Replay, empty view | frozen world (stack rebuild, as-of admission, directive index); `Replay` with the empty view; `relookup` for unqualified and namespace-qualified rows; `lookup_as`; the guard; `lookup_levels`/`visible_at`; `WrittenRefs::name` | self-check: 100 % of rows reproduce or carry a listed `Unanswerable` reason, on the corpus, `<bits/stdc++.h>` and one LLVM unit, with the count per reason reported and `Unreproduced` = 0; `Replay: Send + Sync` | 1, 2 | M |
| 4 | `NsView` | the type and its validation; `NsCounterfactual` renamed; D1-D7, D10, D11 in the world; opening moves; `respell` | WP-3848's tests ported and green; one test per derived set and per `ViewError`; **view oracle**: for N seeded in-place namespace renames and wraps over the corpus, with planted same-name declarations in the destination, replay under the view equals the rows of kiln's parse of the edited text, 0 mismatches, skipped cases counted | #1020 merged; the `kiln_ast` half can start beside 1 and 2, the join needs 3 | M |
| 5 | ADL, operator, per-specialization and token-less sites | D8, D9; one `Step` per searched name; `Site::Spec`, `TokenLess`, `Ledger`; `relookup_all` | self-check: ADL replay equals WP-3849's recorded sets on every row of the three inputs; the `!=` repro answers `Differs` with `acme::operator!=` gained; `c1` is caught through its ledger row | 1, 3, WP-3849 | M |
| 6 | Contracts | §4.3 as spec text; `Selection::Kept`; `c1`-`c6` and the b cases as conformance tests showing kiln's answer; the view oracle with mutations at the release gate | every counterexample of §4 has a test whose expected answer is not `Same`; the oracle runs in the full gate | 4, 5 | S |
| 7 | Collisions | `collisions()`: for each mover, corresponding declaration, overload, conflict or tag/non-tag coexistence in its new namespace, using sema's redeclaration matching hoisted to `&Ast` | tests per class; until it lands the theorem's premise is unmet and the spec says "any same-name coexistence is unclassified" | 4 | M |

Parallel: 1 and 2 (different files: recording sites against `lookup.rs`);
the `kiln_ast` half of 4 with both; 5 and 7 after their inputs; 6 last.
Critical path: 2, 3, 4-join, 5, 6. Packages 1 and 2 are the only ones that
touch the parse path.

## 7. Open questions

Operator:

1. **Walk.** One walk (recommended; package 2 moves the hot path once,
   behind a measured gate, after the 1.4.0 tag) or a separate replay walk?
2. **The ledger.** Record ADL lookups of discarded substitutions (own
   switch, estimated well under 0.1 MB on an LLVM unit)? Without it kiln
   states the theorem with case a excluded and the post-image parse is the
   only catch. Recommended: record.
3. **Type rename.** Replace `NsCounterfactual` by `NsView` with no
   compatibility shim, since #1020 is in no release?
4. **Errors.** `ErrorUnit` refuses every site of a unit with any error.
   Acceptable, or should sites before the first error answer? Recommended:
   refuse all (exactness over reach).
5. **Collisions before the contract.** Ship packages 3-6 with the theorem's
   collision premise marked unmet until package 7, or hold the spec text
   until 7 lands? Recommended: ship, marked.

Client:

1. Are all edits order-preserving (rename or wrap in place)? Any edit that
   relocates text needs positioned moves, a larger design.
2. Does an edit ever write declarations the unit does not have (a
   forwarding using-directive, alias or using-declaration)? Version 1 has
   no way to state them.
3. A renamed root is a `New` namespace, so a name that found the old root
   reports `lost Real(old), gained New(i)` and the rule mapping is yours.
   Acceptable, or is an identity-keeping rename needed?
4. `AdlNotRecorded` for an unqualified respelling of a qualified call:
   acceptable, or should kiln record associated sets for every call with
   class or enumeration arguments (a memory cost on every unit)?
5. Have you written code against `add`/`remove` of #1020, and will you
   treat ledger rows as sites that must answer `Same`?

## 8. Risks

- **Hot path (package 2).** A time regression blocks the whole plan's
  preferred shape. Bounded by the gate and the stated fallback.
- **As-of fidelity.** Rebuilding "the tables as sema saw them at mark W"
  from end-of-unit tables and redeclaration chains can miss state that
  changed later (a flag set by a later redeclaration, a table entry
  replaced). The guard turns a miss into `Unreproduced`, never a wrong
  answer; the risk is reach (too many refusals), measured by package 3's
  per-reason counts.
- **Completeness of the record.** The theorem needs every view-sensitive
  lookup to have a site. A compiler-initiated lookup with no token-less
  role is a silent hole. Only the client's post-image comparison and the
  view oracle find such a hole; each one found becomes a role.
- **No ground truth under a view inside kiln** except the view oracle. Its
  edits are renames and wraps kiln's test harness can write; views it
  cannot generate are covered only by the client's check.
- **Marks at lookup time.** Moving the mark from "entry built" to "lookup
  ran" touches the recording sites of §18.4. Sites that cannot supply it
  lose their context; if they are many, `NoContext` is common. Package 1
  reports the count.
- **Memory.** +8 B per reference dense is accepted only up to +50 % on the
  table; the run-length form adds a binary search per query.
- **Concurrency with WP-3849/3850.** Package 1 edits the same recording
  code as 3849; it must start from 3849's merged head.
- **Scope.** Seven packages, two on the parse path, behind a client whose
  planner refuses in the meantime. The first client-visible value is
  package 4 (end-of-unit qualified lookups under the full view); 3 gives the
  rename client its query.
- **The proof stays the post-image parse.** Nothing here replaces it;
  `Kept` and `open` are planner inputs.
