# WP-3890: KQ-A/B/C reconciled with WP-3854 (delta design)

Design review, 2026-12-01 03:45 ET. Status: proposal, nothing implemented. Delta to `docs/design/replay.md` (its
§2, §3.3 D1-D11, §4 stay valid unless amended here). Basis: the client's KQ-A/B/C request (KQ-A/B/C, V1-V10, repros,
supervisor amendments, the 03:39 collision follow-up); `origin/ext/wp-3848` `2ea0c228f` (`ns_lookup.rs`,
spec/ast.md §4.3.1); `origin/ext/wp-3849` (§18.13.10, the recorded [over.match.oper]/4 searches);
clang++-19 and clang++-22 `-std=c++20 -fsyntax-only` on 46 files in
`docs/design/replay-kq/`
(every client repro pre and post, the V2/V5 probes `v2a`-`v2e`, `v5a`-`v5b`, the collision probes
`k1`-`k8`). Nothing was built; sizes are estimates.

Operator decisions built in (12-01 03:37-03:38 ET): **Q1 one walk; Q2 record the ledger and report its
bytes; Q3 rename `NsCounterfactual` to `NsView`, no shim; Q4 `ErrorUnit` refuses every query of a unit
with any error; Q5 ship packages 3-6 with the collision premise unmet, the client refusing any same-name
coexistence until package 7.** Q5 is an invariant here (§3.6), not a note.

## 1. Verdict

**KQ-A/B/C are WP-3854, cut along a different seam, and the cut is better.** Adopt the client's view
(`from`/`to`/`placed`/`retarget`), its `Spelling` and its three-way answer, with these changes:

1. `retarget` is kept as *declared intent*, checked by kiln at the declaration's own row; it is not a
   consequence kiln believes (§2).
2. The answer gains a fourth verdict, `Kept` (selection proven the same, sets differ). "winner ∈ post ⊆
   pre" is **not** a theorem for `Same` (§4 V2: two checked counterexamples to the client's wording, one
   new).
3. V4, V5, V10 are amended; V11 (collision) is new (§4).
4. KQ-A needs no scope record and no one-walk move for most rows: two theorems (T0, T1 in §3.4) let the
   as-written name be judged from the tables, a per-row mark and one flag. It ships in two steps; only
   its last step waits for package 2.
5. WP-3848 lands as it is. Its query is an end-of-unit set query; it is not `relookup` and cannot
   satisfy V4 (repro A1). No shape change is needed before it lands; three notices go to the client
   (§6).

All nine repros give the client's expected answer under this contract, with two differences of detail
(A2, B2; §5).

## 2. Mapping and shape decisions

| request | WP-3854 items |
|---|---|
| KQ-A | §3.2 `NsView` (package 4), the qualified half of §3.4 `relookup`/`lookup_as` (package 3), D1-D7, D10-D11; the mark column of package 1; WP-3848 as the table half |
| KQ-B | package 5 (ADL, operator, per-specialization, token-less, ledger sites), §4 contract 2, package 6; plus WP-3887 (re-run of overload resolution), which 3854 did not have |
| KQ-C | package 1 `lookup_contexts`, package 2 (one walk), package 3 (scope replay): WP-3696's record under the view |

| shape | client | 3854 | decision |
|---|---|---|---|
| view | one root `from`, path `to`, `placed: DeclId -> S\|M` (default per opening, exceptions), sides | edit list (`new_ns`, `rehome_ns`, `moves`, `remove`, `respell`, `order`) | **Adopt the client's as the only public constructor.** It states where text lands and it is total over the subtree, so kiln can detect an unplaced declaration (V7); an edit list cannot. kiln lowers it to 3854's edit list internally (one implementation of D1-D11). `remove`, `rehome_ns` and `order` are not expressible, which is right: the client deletes nothing, said identity-keeping re-homing would be wrong (§9.3), and never reorders. |
| namespaces | (namespace `DeclId`, side) | `NsRef::{Real, New}` | **Merge:** `ViewNs::{Unit(DeclId), Split(DeclId, Side), Created(u32)}`: a namespace outside `from` (or the unit), a side of one under `from`, a component of `to` the unit lacks. `Split(P, M)` is the namespace a header `namespace P` extends in its M parent (§3.1); when that is a resident, `view.resident(P)` names it. |
| `retarget` | the side a directive or alias denotes, per declaration | `respell(site, spelling)`, kiln derives the target | **Merge.** `respell` alone is circular for the client: it needs the view to choose a spelling and the spelling to build the view. `retarget` breaks the cycle. Rules in §3.2. Extended to namespace-qualified using-declarations (the side its qualifier denotes), which the client's A4 flow needs. |
| answer | `Same \| Changed{step, lost, gained, selected} \| NotRecomputed(why)` | `Relookup{verdict, steps, open}` | **Merge** (§3.3): the client's three names and compact payload, plus `Kept`, plus 3854's `open` bits; the full step list moves to `explain(row)`. |
| `overlay(stays)` | the same view, those units placed S | none | **Adopt.** A layer over the base view: O(stays) to build (validation only); derived sets are memoised per namespace side with the set of sides each read, and a memo is reused when none of them is dirty. An opening in `stays` changes its default; its listed exceptions stay. |
| `Spelling` | `{global, ns: (DeclId, side), drop, tail_from}`, kiln derives identifiers | `{global, path: [Symbol], name}` | **Adopt the client's**, lowered to 3854's. The client can then name nothing the view lacks. Addition: `spell(row, &Spelling) -> Result<Vec<Symbol>, SpellError>` returns the identifiers kiln judged; the client writes exactly those (otherwise the unnamed/inline rule exists twice). A tail component with template arguments is judged by its template-name only (the arguments are rows of their own). |
| rows | written-reference rows of every role | `Site::{Ref, Spec, TokenLess, Ledger}` | same thing; Implicit rows (WP-3886) are `TokenLess`. |

## 3. The reconciled contract

### 3.1 The view

```rust
pub enum Side { S, M }
pub struct NsView<'a> {
    pub from: DeclId, pub to: &'a [Symbol],
    /// Every namespace-definition lexically under `from` (its own openings
    /// included) has an entry: where its header lands and the default of its
    /// direct members. Any other namespace-scope declaration may have one
    /// (an exception: a wrap run). Linkage and export blocks are transparent.
    pub placed: &'a [(DeclId, Side)],
    /// Using-directives, namespace aliases and namespace-qualified
    /// using-declarations: the side the image's text is meant to denote.
    pub retarget: &'a [(DeclId, Side)],
    /// Openings (or wrap runs, by first declaration) whose image header
    /// differs from the written one in `inline`. Default: as written.
    pub inline_headers: &'a [(DeclId, bool)],
}
impl Replay { pub fn new(ast, &NsView) -> Result<Replay, ViewError>; pub fn overlay(&self, stays: &[DeclId]) -> Replay; }
```

- **Coupled declarations** (3854 D6, D7) have no entry of their own: enumerators, anonymous-union
  members, friends first declared in a class, block-scope `extern` declarations, classes declared by an
  elaborated-type-specifier follow their anchor (`ViewError::CoupledListed`). D6 is amended: members of
  linkage and export *blocks* are placed individually, as the client does.
- **Existence (V4).** Side X of namespace P exists at mark `w` iff before `w` (a) the header of an
  opening of P placed X, or (b) the first declaration of an X exception directly in an opening placed
  the other side, or (c) for M, an opening of the resident, has been seen. A created `to` component
  exists from the first M header or wrap. An empty opening counts.
- **What `Split(P, M)` is** ([namespace.def.general]/2, checked `k2`, `k3`, `k8`): the name P is
  searched in the M parent and every element of its inline namespace set, as of the header. A namespace
  found: P's M side *is* that resident. Nothing: a new namespace. A non-namespace, or two namespaces:
  the image is ill-formed or implementation-divergent (clang accepts `k8` silently): `Collision` (§3.6).
- **Inline (V5).** A side is inline iff its first opening in translation order (a resident's included)
  is written `inline` (WP-3850's flag, or `inline_headers`). A later inline header on a non-inline side
  is an error in the image (`v5b`): `InlineMismatch`. A first header without `inline` on a side whose
  namespace was inline is well-formed and changes lookup (`v5a`): kiln replays it with the derived flag,
  it does not refuse.
- **Split entities.** A view that leaves declarations of one entity on both sides (redeclarations; a
  class and its out-of-line member definitions, explicit specializations or deduction guides; a
  block-scope `extern` and the namespace-scope declaration) makes two entities out of one `DeclId`. Not
  a `ViewError` (V1): `view.issues()` lists it and every row that reads the entity's name in either side
  answers `NotRecomputed(SplitEntity)`. C-language-linkage entities are exempt (one entity, a home per
  declaration, 3854 §3.5).
- `ViewError` (the view is unusable): `BadIndex`, `NotUnderFrom`, `NotNamespaceScope`, `CoupledListed`,
  `ToUnderFrom` (the destination lies inside the root; no version handles the recursion), `Reserved`,
  `LinkageChange`. Everything else is per row.

### 3.2 Declarations that name a namespace (V6, V8)

For a using-directive, alias or namespace-qualified using-declaration `d`:

- With a `retarget` entry, every *other* row sees `d` denote that side (D5), or bring the set its
  declarator finds in that side as of `d`'s mark (D1). `d`'s own row is `Same` iff its text, replayed at
  its mark, finds exactly that side (and, for a using-declarator, the same set of declarations). If the
  side does not exist at `d`, readers answer `DependsOn(d)`.
- Without one, `d` denotes what its text finds under the view (3854's derivation); its row is `Same` iff
  that is a side of the same namespace. Text that finds nothing: its row is `Changed{lost}`, readers
  `DependsOn(d)`.
- Answers of other rows are therefore *conditional*: they hold for an image in which each retargeted
  declaration is written with a spelling whose own row or `lookup_as` answered `Same`. That condition is
  part of V9.

### 3.3 Answer

```rust
pub struct Answer { pub verdict: Verdict, pub open: Open }      // `open`: 3854 §3.4
pub enum Verdict {
    Same,
    /// Sets differ; the selection is proven the same (§4 V2).
    Kept { step: u16, lost: Vec<Found>, gained: Vec<Found>, by: KeptBy },   // Subset | Rerun
    Changed { step: u16, lost: Vec<Found>, gained: Vec<Found>, selected: Selected },
    NotRecomputed(Why),
}
pub enum Selected { NotACall, NotRun, Decl(ViewDecl), Ambiguous, NoneViable }
```

- `step` is the first step that differs, in the order kiln ran them (a qualified name: component 0, 1,
  ..., terminal; an operator: one per searched name and phase, WP-3849). `Found` is 3854's (entity or
  `ViewNs`, using-declaration found through, route). Element identity is 3854 §3.5: entity, plus the
  using-declaration found through, plus the declaration's home for C-linkage entities. That is the
  supervisor's V2 route amendment.
- A namespace step is the same when it finds a side of the namespace it found before; which side follows
  from the text and is in `explain`. A directive or alias target row with a `retarget` entry must find
  that side.
- `lookup_as` judges the spelling: each path component must denote the corresponding prefix of `ns`'s
  path, the tail and the name what the row found before. On a call row it judges the qualified form, no
  ADL.
- `Selected::NotRun` until WP-3887 re-runs overload resolution.

### 3.4 Theorems that give `Same` without a replay (spec text, V2)

- **T0, untouched name.** Let A be: both sides of every namespace under `from`; the namespaces on `to`'s
  path; the proper ancestors of `from` and of `to` below their lowest common ancestor; the inline
  namespace sets and the end-of-unit using-directive closure of all of these. If no name a row looked up
  (every component, every searched operator name, the [over.match.oper]/4 names) is bound in a namespace
  of A, and none is the name of `from` or of a created `to` component, the row is `Same`. Proof sketch:
  the view changes only table entries of A and the namespace chain inside A; the tables of local, class
  and other namespace scopes are unchanged for that name.
- **T-table, per step.** A qualified step in a namespace that is neither a side nor on `to`'s path,
  whose own set is non-empty, is unchanged.
- **T1, inner hit.** A non-dependent unqualified lookup whose recorded found set lies in a block,
  parameter, template-parameter, class or enumeration scope stopped there, and those scopes are
  invariant under any `NsView`. `Same` unless an element is a derived declaration (a block-scope
  using-declaration or alias: then D1/D5 decide, by §3.2).
- **Namespace-level hit.** Otherwise the inner levels were passed and still are; the answer is the
  replay of the namespace levels of the site's chain under the view (D10, D3 joins, D11) at the row's
  mark. This needs the walk (package 2) and one recorded bit, `BLOCK_DIRECTIVE_VISIBLE`; with the bit
  set the row needs the scope record (`NeedsScopeReplay` until KQ-C).
- Call rows: §4 V2.

A debug switch disables the theorems, and the V3 lane requires theorem-`Same` = replay-`Same` on every
row it can replay.

### 3.5 `NotRecomputed` reasons (delta to 3854 §3.6)

Kept: `Off`, `NoContext`, `Imported`, `LateImport`, `ErrorUnit`, `Unresolved`, `Unreproduced`,
`ChainNotDerivable`, `DependsOn`, `AssocFromOverloadSet`, `AdlNotRecorded`, `SpellingUnsupported`,
`Limit`. Dropped: `OrderChanged`. New: `Unplaced(decl)` (V7), `InlineMismatch(ns)`, `SplitEntity(decl)`,
`Collision(decl)` (V11), `LedgerChanged(row)` (V2), and two phase reasons, `NeedsScopeReplay` and
`NeedsCallReplay`. The phase reasons are listed in the WP-1719 not-implemented inventory against rows
3891 and 3887 and are deleted by them.

### 3.6 Collision invariant (V11; operator Q5, client follow-up 03:39 ET)

**Scope, final.** A *binding* of a mover is every name it introduces into its M namespace T: its own
name; the names of its unscoped enumerators and anonymous-union members; every declarator of a
using-declaration and every enumerator of a `using enum`; an alias's name; and the names its coupled
declarations bind in T without being found there (friends first declared in a moved class, block-scope
`extern` declarations, classes introduced by an elaborated-type-specifier). A binding **collides** when
T binds the same name in the unit, by any resident declaration of those same kinds, anywhere in the unit
(not as of a position: a later resident conflicts just as well), overloads with other signatures
included.

This corrects the provisional answer in two places:

- **T's own scope only, not its inline namespace set.** Declarations correspond, and potentially
  conflict, only when a name is bound to both in one scope ([basic.scope.scope]/4, /6; "same target
  scope" in [basic.link]). Members of an inline namespace are not bound in the enclosing one; they are
  reached by lookup ([namespace.def.general], [namespace.qual]/1). Checked: `k1` (same-name variable,
  function and class in `acme` and in `acme::v1`) compiles; `k1u` shows the only effect is an ambiguous
  lookup at a use, which is a row. Using-declarations bind in T ([namespace.udecl]/10: `k6`, `k6b` are
  errors): included, as proposed. Names reached only through using-directives: not collisions (`k5`
  compiles), as proposed.
- **Two additions.** Coupled bindings (`k4`: a friend defined in a moved class redefines a resident,
  with no lookup row anywhere; `k7`: a block-scope `extern`). And the namespace-header rule of §3.1, the
  one place the inline set does count ([namespace.def.general]/2).

**Where it is enforced: both.**

- View: `replay.collisions() -> &[Collision { mover, name, target: ViewNs, with: Vec<DeclId> }]`, built
  with the view (one table probe per binding). The soundness theorem's premise is that this list is
  empty; an unused mover that collides has no row to refuse (`k4`). The client reads the list to choose
  stays; it emulates nothing.
- Row: a row answers `NotRecomputed(Collision(mover))` when any of its steps reads the entry (T, name)
  under the view, by any route (own set, inline set, directive, using-declaration, ADL), or its recorded
  found set holds the mover's or a collider's entity. So no `Same`, `Kept` or `Changed` is ever issued
  over an identity kiln has not classified.
- Package 7 replaces the by-name rule by classification (redeclaration, overload, conflict, tag/non-tag
  coexistence) and refuses only the first and third.

## 4. V1-V11

- **V1 total: confirmed.** View-level `ViewError`s are the six of §3.1; everything else is a per-row
  reason.
- **V2 recomputed: amended.** The three example theorems, as stated:
  - *"no table a step read is changed"*: sound as T0/T-table/T1.
  - *"equal found sets per looked-up name with the same arguments"*: sound only with three premises. (a)
    The looked-up names include the [over.match.oper]/4 search of `operator!=` in each `operator==`
    candidate's namespace. Checked, **new** (`v2a`): `legacy::B{} == legacy::A{}` with `operator==(A,
    B)` and `operator!=(A, B)` in `legacy`; moving only the `operator!=` leaves the found set of
    `operator==` equal, makes it a rewrite target, and the reversed candidate wins (the value flips;
    both images compile, clang 19 and 22). WP-3849 records that search, so the premise is checkable. (b)
    Sets compare by element identity (§3.3): `v2b`, one C-linkage entity found through two declarations,
    the one with the default argument moves away, the entity set is equal and `cf()` no longer compiles.
    (c) Every ledger row is `Same` (3854 §4.1 case a, `c1`: equal sets, a nested ADL lookup in a
    discarded substitution flips the selection). kiln enforces (c): with `lookup_ledger` off a call row
    under a non-empty view is `NotRecomputed(Off)`; with a changed ledger row it is
    `NotRecomputed(LedgerChanged)` unless T0 covers it.
  - *"non-dependent call, winner ∈ post ⊆ pre"*: **not a theorem for `Same`.** It proves the selection,
    under premises: the row has a recorded winner; sets are *candidate* sets with element identity, each
    candidate tagged plain, rewritten or reversed, and the /4 search sets are *equal* (that search is
    anti-monotone: losing an `operator!=` adds candidates, `v2a`); `adl_applies` and `category`
    unchanged; the winner and its using-declaration are in post; (c) above. Even then the program can
    differ: a dropped candidate may have been the only reason a class template was instantiated (3854
    `c4`). The answer is therefore `Kept`, never `Same`, and never for a dependent row or a
    definition-context set. The client already accepts `Differs{Kept}` (3854 §9.5).
  - Probed and not counterexamples: a deleted winner stays the winner (`v2d`); an ambiguous
    non-dependent call cannot have a recorded winner (clang rejects `v2e` even inside a templated
    requires-expression); `[[deprecated]]` is per entity and positional, the view does not reorder, and
    a split entity is refused (clang 19 ignores the attribute on a using-declaration, `v2c`;
    found-through is in the identity anyway); default arguments of one non-C entity are per entity at
    namespace scope, and a split is refused.
- **V3 identity: confirmed**, with three lanes (§7): the empty view; for each top-level namespace as
  `from`, everything placed S and a fresh `to`; both with theorems on and off.
- **V4 positional: amended.** "Precedes" is admission at the row's lookup-time mark (the count of
  declarations when kiln ran the lookup). (a) In a complete-class context the mark is taken when the
  deferred body is parsed, at the outermost class's end; for namespace levels that equals the body's
  position except for names a later member binds into the namespace (an elaborated-type-specifier),
  which are coupled to the class. (b) Per-specialization rows: the ordinary part reads at the template
  definition's mark, ADL at the mark where kiln instantiated (`adl_mark`); the end of the unit is also a
  point of instantiation ([temp.point]/7) and kiln records the one it used. (c) Existence is §3.1's
  rule; "a declaration placed in it" must read "an opening placed there, or an exception run".
- **V5 split: amended.** Inline is derived per side from the first opening as the image writes it, not
  carried over (`v5a`, `v5b`). `InlineMismatch` is only the ill-formed case. The M side is the resident
  found by the header rule over the inline set, not always `to::P`.
- **V6 retarget: confirmed as §3.2**, with the stated conditionality and the no-entry default.
- **V7 unplaced: confirmed.** Only a namespace-definition can lack a placement (other declarations
  inherit); rows reading either side of that namespace or its parent's entry for its name answer
  `Unplaced`.
- **V8 sets: confirmed**, by element identity; the set is the D1 set at the using-declaration's own
  mark. A namespace-terminal row under `from` is §3.3's side rule.
- **V9 proof: confirmed as a conditional statement.** If `collisions()` and `issues()` are empty, the
  image applies exactly `placed` and `inline_headers`, writes each respelled row with identifiers from
  `spell`, and every retargeted declaration is `Same` at its own row or respelled by a `Same`
  `lookup_as`, then for each row answering `Same` kiln's parse of the image records the same entity
  (through the view's mapping), and for `Kept` the same selection. Argument: 3854 §4.3's induction; its
  premises (completeness of the record, bound pattern nodes) are unchanged. It says nothing about a row
  answered `Changed` or `NotRecomputed`, and nothing when the image has errors elsewhere.
- **V10 cost: amended.** Build: linear in the declarations under `from`, the direct members of the other
  namespaces of A's first three groups, and the using-directives of A (the closure is walked, its
  members are not enumerated). A closure may hold `std`. Rows: O(1) *amortised*: one probe of the name
  in each namespace of A, memoised per distinct name, then T0. The client's extra condition "no
  associated namespace there" is not needed. `overlay`: O(stays) to build; the first query through a
  dirty side pays that side's derived sets.
- **V11 collision: new**, §3.6.

## 5. Repros

All pre-images compile with clang 19 and 22. Post-images were written by hand and compiled.

| | kiln's answer | client's | post-image check |
|---|---|---|---|
| A1 view 1 | r1 `Changed{step 0, lost: legacy}` (no S side exists at r1); `lookup_as` `::acme::x` `Same`; r2 `Same` | equal | naive: "undeclared identifier 'legacy'"; fixed: compiles |
| A1 view 2 | all `Same` | equal | compiles |
| A2 | `Changed{step 0, lost: legacy}` | **differs in detail**: the client names the alias as lost. With the whole block M there is no S side of `legacy`, so the first step fails. The alias is the lost element (step 1) only when something of `legacy` stays S before r1 | clang, both variants: "undeclared identifier 'legacy'" / "no namespace named 'sub' in namespace 'legacy'" |
| A3 | `Changed{step 0, gained: Split(legacy::sub, M)}` once the namespace-level walk lands; `NeedsScopeReplay` before | equal | assert fails (`r == 2`) |
| A4 | using-declarator `Changed{lost: f(long)}` | equal | assert fails |
| A5 | `Changed{step 0, lost: legacy}`; `::acme::a::g` `Same` | equal | "undeclared identifier"; fixed compiles |
| B1 | per-specialization row of `+`: ADL step gains `acme::operator+`; dependent, so `Changed`; `selected: acme::operator+<P>` from WP-3887, `NotRun` before | equal | `k<P>() == 2` |
| B2 | `Changed{lost: legacy::operator+(Q, const char*), gained: ::operator+(Q, int), selected: it}`; with `overlay({k})` `Same` | **adds `lost`**: the hider is lost too | `k() == 2` |
| C1 | `relookup(T)` `Changed{lost: T}` (already at the namespace-level step of KQ-A); `acme::T` `Changed{step 0, gained: U::acme}` (KQ-C: a new name at class level); `::acme::T` `Same` | equal | error; `g() == 9`; `g() == 1` |
| C2 | `Changed{gained: other::h through acme's directive at the global level, selected: other::h}`; `::h` `Same` (own set non-empty, directives not searched) | equal | `k() == 2`; `::h(1) == 1` |

No collision in any repro (`sub`, `k`, `P`, `T` are not bound in `acme`).

## 6. WP-3848

`lookup_in_namespace(ast, ns, name, cf)` is the qualified step of `relookup` at the end-of-unit mark,
with no comparison. It stays, as `Replay::in_namespace(ViewNs, DeclName)`, for the rename client and the
ported tests.

| 3848 | here |
|---|---|
| `new_ns` | created `to` components, and M sides with no resident |
| `rehome_ns` | internal only; the split view never produces identity-keeping re-homing |
| `add` + `remove` of one declaration | `placed M`; the declaration keeps its own position, so round 2's "an added declaration has no order" refusal disappears |
| a lone `add` or `remove` | not expressible (v2 `add_using_*` edit kinds) |
| `Err(Unanswerable(directive))` (written name not re-resolved) | re-resolved at the directive's mark, or `retarget`; `DependsOn(directive)` when broken |
| `NsUsingSet::NotRecomputed` | the declarator is replayed (D1); `DependsOn(using)` when broken |
| `Err(UsingNamesNothing)` | own row `Changed{lost}`, readers `DependsOn` |
| round 3: partial move of a multi-declared entity refused | `SplitEntity` |
| `NsRef` | `ViewNs` |

Round 4's two refusals are the fail-closed forms of V2 (using sets) and V6 (directive names) and are
correct to land. **No shape change before #1020 lands**; the client has no code against it (3854 §9.5).
Tell the client:

1. #1020 answers "what does `N::name` find at the end of the unit". It is not positional (A1 view 1: it
   reports `legacy` present at r1) and must not be used as a `Same` oracle for a row.
2. `NsCounterfactual`/`add`/`remove`/`NsRef` are replaced by `NsView`/ `placed`/`ViewNs` in package A2,
   no shim (Q3).
3. Its `Unanswerable` and `NotRecomputed` cases become answers in package A3; until then treat them as
   `NotRecomputed`.

## 7. Package plan (replaces 3854 §6)

| # | package | content | exit criteria | needs | size |
|---|---|---|---|---|---|
| A0 | WP-3848 | lands as is | round 4 review, land check | - | - |
| A1 | Marks | switch `ref_marks` under `written_refs`: lookup-time mark per row (4 B), `BLOCK_DIRECTIVE_VISIBLE`, the directive index | off: tracked memory byte-identical, time within noise (`<bits/stdc++.h>`, one LLVM unit); on: bytes per row reported; rows without a lookup-time mark counted (`NoContext`) | WP-3849 merged | S |
| A2 | Split view | `NsView` (rename, Q3), lowering, existence, header rule, inline derivation, `issues()`, `collisions()` by name (V11), `overlay`, as-of admission in 3848's `View`, `Replay::in_namespace` | 3848's tests ported; one test per `ViewError`, per `issues` kind, `k1`-`k8`, `v5a`-`v5b`; overlay equals a rebuilt view on seeded stays | #1020 merged | M |
| A3 | Relookup of names (KQ-A core) | `Answer`; chain replay from `::` or a T0/T1 first component; using-declarators, targets, `retarget`; `lookup_as` with `global`; `spell`; the guard; T0, T-table, T1; a first component that needs the walk answers `Changed{lost}` with `open: GAINED_NOT_SEARCHED` when its namespace side does not exist at the mark, else `NeedsScopeReplay` | repros A1, A2, A4 and A5 answer as in §5 (A5 with the flag); **V3 lanes** at 100 % `Same` or a counted listed reason, `Unreproduced` = 0, theorem = replay; **V9 oracle v1**: seeded splits over the test corpus (renamed headers, wrap runs, planted same-name residents), kiln parses the image, rows mapped by token, 0 violations over rows answering `Same`, skipped cases counted | A1, A2 | M |
| 2 | One walk | 3854 package 2, unchanged (Q1) | unchanged | after the 1.4.0 tag | M |
| A4 | Namespace-level first component (KQ-A complete) | the frozen world's topology half through the `World` seam (D3 joins, D10, D11); removes `GAINED_NOT_SEARCHED` | repros A1-A5 and C1's `relookup(T)` exact, repro A3 `Changed{gained}`; oracle v1 re-run with `Changed` rows compared too where the image compiles | 2, A3 | S-M |
| B1 | Record for calls | `adl_contexts`, `lookup_ledger` (**ledger bytes reported on the three inputs, in `Ast::memory()`**, Q2) | 3854 package 1's criteria for these two switches | WP-3849, 3885, 3886 merged | M |
| B2 | KQ-B | 3854 package 5; V2's equal-set rule and `Kept{Subset}`; ledger sites; the builtin-operator gap (a row, or the holder answers `NotRecomputed`) | ADL replay = WP-3849's sets on every row of the three inputs; `v2a`, `v2b`, `c1`-`c6` each have a test whose answer is not `Same`; repros B1 and B2 except `selected` | A3, B1 | M |
| B3 | WP-3887 | re-run of overload resolution under the view: `selected`, `Kept{Rerun}` | its own design first (no prior art: Fable) | B2 | L |
| C1 | Scope record | 3854 package 1 `lookup_contexts` (nodes, local rows) | 3854's | A1 | M |
| C2 | KQ-C | 3854 package 3 scope replay under the view; `lookup_as` without `::`; block-scope directives; deletes `NeedsScopeReplay` | repros C1 and C2; V3 lanes over unqualified rows; `lookup_levels`/`visible_at` for the rename client | 2, A4, C1 | M |
| 6 | Contracts | §3.4, §4 and 3854 §4.3 as spec text; oracle with mutations in the full gate | every counterexample has a test; the oracle runs at every tag | B2, C2 | S |
| 7 | Collisions classified | 3854 package 7; narrows V11 | tests per class | A2 | M |

- **Critical path:** A0, A2, A3 (A1 beside A2), then 2, A4. First client value is A3: every row answers,
  and anything not `Same` can be written with a checked `::`-qualified spelling.
- **Parallel now:** A1 (sema recording sites) and A2 (`kiln_ast`) touch different crates; package 2
  (`lookup.rs`) can run beside both once 1.4.0 is tagged. B1 beside A3. C1 beside A4. 7 any time after
  A2.
- **Blocked on operator questions:** nothing on the critical path. N2 below only moves the oracle
  between CI and the gate.
- V3 lane mechanics: an environment switch in the style of `KILN_VERIFY_WRITTEN_REFS`; test corpus in
  `cargo xtask ci`, the two big inputs in the full gate.

## 8. Operator questions

Decided 12-01 (recorded, no action): Q1 one walk; Q2 ledger recorded, bytes reported in package B1; Q3
`NsView`, no shim; Q4 `ErrorUnit` refuses the whole unit; Q5 ship marked, enforced as V11.

New, with recommendations:

- **N1. Ship A3 before the walk?** A3 answers most rows exactly and the rest with an explicit refusal or
  the flagged `Changed{lost}`; A4 completes it after package 2. Recommended: yes, ship A3 first (the
  client can proceed with `::` spellings). Alternative: hold KQ-A until A4.
- **N2. Where the V9 oracle runs.** Recommended: small seeded set in `cargo xtask ci`, full seeded set
  with mutations in the full gate before every tag.
- **N3. Phase reasons vs the no-static-gaps rule.** `NeedsScopeReplay` and `NeedsCallReplay` are "not
  yet implemented" sites by design. Recommended: allow them, inventoried against rows 3891 and 3887,
  which delete them.

## 9. For the client

1. `Kept` exists and "winner ∈ post ⊆ pre" never gives `Same` (V2); `retarget` may carry
   namespace-qualified using-declarations and a missing entry means "text as written" (§3.2); respelled
   names are written from `spell`; collisions are read from `collisions()` (§3.6).
2. Question: does the edit ever change `inline` on a header it writes (a copied header of a wrap, a
   renamed root)? If so it says so in `inline_headers`; otherwise each side's flag is the first header's.
3. Question: one view has one root. Do several roots of one migration have to interact in one view?
4. A2 and B2 differ in detail from your expected answers (§5).
