# WP-5250: as-written certification of dependent unqualified calls and operators

Status: design. Builds on the operator rule (WP-5174), selection coverage
(WP-5165), template-id recognition (WP-5243) and the ADL reach record
(WP-5249).

## 1. Problem

A namespace move or split leaves most names of a template pattern as written.
For a non-dependent name the projected lookup answers whether the written
spelling still means the same thing. For a dependent unqualified call
`f(t)`, a dependent template-id call `f<T>(t)` and a dependent operator
expression `a + b`, the meaning is fixed in two steps:

- unqualified lookup of the name runs once, in the template definition
  context ([temp.res.general]/1, [temp.dep.candidate]/1);
- argument-dependent lookup runs per instantiation, from the associated
  entities of the argument types, in the definition context and the
  instantiation context ([temp.dep.candidate]/1, [basic.lookup.argdep]);
- for operators the same split holds per searched operator name
  ([over.match.oper]/3.2), and C++20 adds rewritten candidates whose
  admission depends on a second lookup ([over.match.oper]/3.4 and /4).

Today these sites refuse with `DependentName`. This design defines

```rust
pub fn dependent_site_admissible(
    session: &RequalSession<'_, '_>,
    site: WrittenRefId,
    observer: TemplateIdObserver,
) -> Result<DependentLost, DependentSiteRefusal>
```

which answers, for one session, whether the site can stay as written.

## 2. Terms

- **Site**: a written-reference entry of a template pattern that is the
  callee name of a dependent unqualified call, or a dependent operator
  token (D1).
- **Member**: an entry of the site's selection group (WP-5165). A site with
  no twin is the only member of its group.
- **Def(m, n)**: the recorded definition set of member `m` for searched
  name `n`: the found set of `found_at_definition(m)`, as a set of found
  keys `(first declaration of the function, the declaration lookup found)`,
  the same key `found_key` builds for the other rules.
- **Def'(m, n)**: the same lookup, at the same site, in the edited view.
- **Row**: a per-specialization row (`SpecRef`) or a keyed row (`SubstRef`)
  whose entry is a member.
- **Ā(r, n)** and **Ā'(r, n)**: the argument-dependent set of row `r` for
  name `n`, computed in the original and in the edited view at the
  end-of-unit limit (D7).
- **Selection** of a row: its `entity`, with its routes.
- **Failure row**: a keyed row with no entity and without
  `SUBST_DEPENDENT`, in a key whose outcome is a failure or "not
  satisfied".

## 3. Decisions

**D1. Sites.** The query answers for two kinds of entry, both with
`REF_DEPENDENT`:

1. role `Expr`, `REF_DEPENDENT_CALL` set, no qualifier, not `REF_MEMBER`,
   and a definition found set that is empty or holds only namespace-scope
   functions and function templates (directly or through using-shadows),
   without `FOUND_DEPENDENT_BASE` and `FOUND_UNRESOLVED_USING`;
2. role `Operator`, with an operator search record whose entries are
   `SEARCH_PER_INSTANTIATION`.

Every other entry is `NoEvidence(NotASite)`: qualified dependent names,
member access, a name whose definition lookup stopped at a class scope
(`REF_WOULD_BE_DEPENDENT` member calls), a dependent overload set that is
not a callee, and a definition set that names a block-scope declaration or
a non-function.

**D2. The recorded definition set is the existing definition found set.**
No new record is made for it. For a named call it is the found set of
`found_at_definition(site)`; its `FOUND_ADL` flag says whether
argument-dependent lookup can extend it. For an operator it is, per
searched name of the pattern entry's operator search (the operator itself
and the rewrite targets `operator==` and `operator<=>`), the unqualified
part of that search. The query trusts the record only after replaying it:
the same lookup on the original view must return exactly `Def(m, n)`, else
`NoEvidence(RecordMismatch)`. The replay is what ties the record to the
view the edited lookup is compared against.

**D3. The answer is for the selection group.** `selection_group(site)`
(WP-5165) gives the members. Twin parts are written copies of one
declaration part, and an implementation may read any of them, so:

- every definition-set clause is evaluated at every member, at that
  member's own position and scope;
- the rows of the group are the union of the rows of its members;
- every row clause is evaluated against every member's `Def'`.

The algorithm walks members in source order whatever member was asked
about, so every member of a group gets the same answer, including the same
refusal payload.

**D4. Evidence gates come first.** Before any lookup, each of these is
`NoEvidence`: modules active; the site or a member written through a macro
expansion the source-site check cannot answer; substitution keys off;
`selection_group` or `selection_coverage` of any member not `Complete`;
a row whose route state is not `Complete`. A typed refusal is reported
only when the evidence under it is whole.

**D5. Definition-set clauses.** For each member `m` and searched name `n`,
with `Def'(m, n)` from the projected lookup at the site (an unanswerable
lookup is `NoEvidence(Lookup)`):

1. *Shape.* `Def'` must be empty or hold only namespace-scope functions and
   function templates. A variable, type, class template, alias, namespace,
   concept, an ambiguous result or a newly found namespace is
   `ShapeChanged`. This is checked before gain: a non-function both
   changes how the call parses and suppresses argument-dependent lookup
   ([basic.lookup.argdep]/1).
2. *Gain.* A key of `Def'` that is not in `Def` refuses. It is
   `GainedExisting` when the gained declaration is not moved by the session
   and its namespace is a destination of the session that exists in the
   original unit; otherwise `Gained`.
3. Keys of `Def` missing from `Def'` are lost candidates. Losing all of
   them is allowed: an empty definition set with argument-dependent lookup
   is well-formed for a plain call ([basic.lookup.argdep]/1); for a
   template-id D12 decides.

These clauses do not depend on rows, so they hold for every instantiation
of the pattern, recorded or not.

**D6. Every recorded selection stays.** For each row `r` with selection `F`
on searched name `n`:

- `F` a class member (an operator found by member lookup): kept, class
  members do not move with a namespace;
- a built-in selection (`SPEC_BUILTIN`): nothing to keep;
- otherwise `F` must be in `Def'(m, n)` for every member `m`, or in
  `Ā'(r, n)`. A selection whose routes are `Ordinary` only must be in
  `Def'(m, n)` for every member. A selection whose routes are
  argument-dependent only must be in `Ā'(r, n)`. A selection found both
  ways needs one of them. Otherwise `SelectedLost`.

**D7. Argument-dependent sets are replayed, on both views, at the end of
the unit.** A named-call row and a keyed row carry the associated set
(`AdlSet`, with bringers) but no argument-dependent found set, so both
sides are computed:

- the associated namespaces of the edited view are the row's `AdlSet`
  projected through its bringers (`project_adl_namespaces`), closed over
  the inline namespace set in the edited view ([basic.lookup.argdep]/3);
- `Ā` and `Ā'` are `adl_lookup` over the original and the projected
  associated namespaces and the associated classes (for friends), with the
  limit at the end of the unit.

The site limit must not be used: the instantiation context of a function
body includes declarations after the template definition
([temp.point], [temp.dep.candidate]/1), and a candidate declared there is
a real selection that a site-limited lookup never sees. The projected
lookup already has an end-of-unit limit internally; this design adds a
public entry for it (§5.2).

The replay is checked against the record before it is used. An
argument-dependent selection of the row must be in `Ā(r, n)`; for an
operator row the recorded argument-dependent found sets of its search
must be subsets of `Ā(r, n)`; a route's found declaration must agree.
A disagreement is `NoEvidence(RecordMismatch)`.

The clause is then `Ā'(r, n) ⊆ Ā(r, n)` as sets of functions; a new
element is `AdlGained`.

**D8. Source order.** The end-of-unit sets over-approximate what a given
instantiation sees: a signature or constraint substitution sees only the
declarations before its own point. The comparison of D7 carries over to
the real sets when the edit keeps the source order of every candidate and
every point of use. The session says so:

- sessions built from opening splits, and counterfactuals that only rename
  namespaces in place, keep source order;
- for any other session (declarations cut and pasted, a namespace
  re-homed) a row passes only when every declaration of `Ā(r, n)` and
  `Ā'(r, n)` is not moved by the session and ends before the edit front;
  otherwise `NoEvidence(SourceOrder)`.

With order kept: an element of `Ā'` visible at a point is an element of `Ā`
visible at the same point, so no real set gains; and a selection found
before its point of use is still before it.

**D9. Failed resolutions are kept only by equal sets.** The subset
argument of §6 preserves a successful resolution. It does not preserve a
failed one: losing a candidate can resolve an ambiguity or remove a
deleted best match, and a substitution failure becomes a success. For a
failure row `r` the query requires `Def'(m, n) = Def(m, n)` for every
member and `Ā'(r, n) = Ā(r, n)`, for every searched name. Any loss is
`NoEvidence(FailedResolutionNarrowed)`. The failure reason is not
inspected.

**D10. A requirement substituted outside a key is not certified.** A
failed call inside a requires-expression is not an error and not a
substitution failure of the enclosing key; it makes the requirement false.
The table records such a failure when the requires-expression is
substituted for a satisfaction key (a concept body, a requires-clause) and
records nothing when it is substituted with a function body, an
initializer or a lambda body. Coverage cannot see the missing row. So a
member that lies inside a requires-expression is answered only when its
part is a `Constraint` part or its holder is a concept definition;
otherwise `NoEvidence(UnrecordedRequirement)`.

**D11. Rewritten comparisons.** For an operator site whose searched names
include `operator==`, each `operator==` candidate of each row (in `Def` or
`Ā`, before or after) keeps its rewrite-target status only if the search
of [over.match.oper]/4 for a corresponding `operator!=`, in the candidate's
namespace from the instantiation context, gives the same answer in both
views. The existing `check_p2468_ne_stability` computes this for resolved
rows; here it runs on the replayed sets, at the end-of-unit limit, for
every row including keyed and failure rows. A change in either direction
is `RewriteTargetChanged`.

**D12. Template-id basis.** When the site is a template-id, the query
calls `template_id_parse_admissible(session, site, observer)` (WP-5243)
after the definition-set clauses. Any refusal is
`TemplateIdBasis(refusal)`. The observer is a parameter because the
answer depends on the language mode and the session holds none: before
C++20 the name must be found as a template, from C++20 an empty or
functions-only lookup followed by `<` is assumed to name a template
([temp.names]/3).

**D13. ADL reach.** The reach record of WP-5249 on the callee entry is
used as follows:

| reach | meaning | use |
|-------|---------|-----|
| `None` | argument-dependent lookup never runs for this call | only D5, D6 on `Def'`, D12 |
| `Fixed(set)` | the associated set does not depend on template arguments | D7 runs once on `set`, with or without rows; the result holds for every instantiation |
| `Dependent` | the associated set depends on template arguments | D7 runs per row |

A definition found set without `FOUND_ADL` is `None`. A named-call entry
with `FOUND_ADL` and no reach record is treated as `Dependent`, which is
the weakest claim, so the query is correct before the record exists.
Operator entries carry no reach and are `Dependent`.

A row of a `Dependent` or `Fixed` site whose `adl` is absent has an empty
associated set; this is relied on only because the row's route state is
`Complete` (D4).

**D14. What `Ok` certifies.** For the unit the session was built from:

- every member's definition lookup finds, in the edited unit, a subset of
  what it found, of function shape (all instantiations);
- every resolution of the group that the unit recorded selects the same
  function, and every recorded failed resolution fails for the same
  candidate sets;
- with reach `None` or `Fixed` the argument-dependent part holds for all
  instantiations; with `Dependent` it holds for the recorded rows.

It assumes every other edited site got its own answer: the arguments, the
template arguments and the set of instantiations are the other sites'
business. `DependentLost` (§5.1) says which candidates are gone and which
of the two scopes applies.

**D15. Block-scope using-directives are projected.** Today a block-scope
using-directive before a site makes the projected lookup unanswerable.
The rule needs it answered. The projected unqualified lookup treats a
directive that is in a block enclosing the site and before it as
[namespace.udir]/2 says: the members of the nominated namespace (and its
directive closure) appear, for this lookup only, in the nearest namespace
that encloses both the function's projected namespace and the projected
nominee. The nominee is taken by declaration identity; the spelling of the
directive is its own site. A directive whose block cannot be shown to
enclose the site, and a block-scope declaration of the searched name, stay
unanswerable.

**D16. Refusals are deterministic.** Order: gates (D4); per member in
source order and per name in search order: replay mismatch, lookup
failure, `ShapeChanged`, `GainedExisting`, `Gained`; then
`TemplateIdBasis`; then per row in table order (per-specialization rows
before keyed rows): the `NoEvidence` reasons of D7 and D8, `SelectedLost`,
`AdlGained`, `RewriteTargetChanged`, then D9. The first refusal wins.

**D17. No per-site scan of the unit.** Everything that is not local to the
site is memoized on the session (§7).

## 4. Algorithm

```
dependent_site_admissible(session, site, observer):
  1. classify site (D1)                               -> NoEvidence(NotASite)
  2. gates (D4): modules, macro site, keys,
     group = selection_group(site), coverage of each member,
     requirement position of each member (D10)        -> NoEvidence(..)
  3. names = searched names (one for a call; the operator search's names)
  4. for m in group.members (source order), n in names:
       def   = recorded Def(m, n)
       check replay(original, m, n) == def            -> NoEvidence(RecordMismatch)
       def'  = lookup(edited, m, n)                   -> NoEvidence(Lookup)
       shape(def')                                    -> ShapeChanged
       def' \ def non-empty                           -> GainedExisting | Gained
       lost.definition += def \ def'
  5. if site is a template-id:
       template_id_parse_admissible(session, site, observer)
                                                      -> TemplateIdBasis
  6. reach = None | Fixed(set) | Dependent (D13)
     if reach == Fixed: check_adl(set, no row)
  7. for r in rows(group) (table order):
       if reach != None:
         (a, a') = adl(r) memoized by (AdlSetId, n)   -> NoEvidence(AssociatedSet |
                                                         RecordMismatch | SourceOrder)
       if r is a failure row:
         def' == def for all m, a' == a               -> NoEvidence(FailedResolutionNarrowed)
         continue
       selection kept (D6)                            -> SelectedLost
       a' \ a non-empty                               -> AdlGained
       rewrite-target status of every operator==
         candidate unchanged (D11)                    -> RewriteTargetChanged
       lost.adl += a \ a'
  8. Ok(lost)
```

Rows with `SUBST_DEPENDENT` select nothing and are skipped; their later
resolution is a row of its own, which coverage accounts for.

For a pack expansion each expansion's resolution is a row; nothing is
special.

## 5. Records and interfaces

### 5.1 Result types (`kiln_driver`)

```rust
pub struct DependentLost {
    /// Definition-set candidates no member finds any more: (member, name, key).
    pub definition: Vec<LostDefinition>,
    /// Argument-dependent candidates a recorded row no longer finds.
    pub adl: Vec<LostAdl>,
    /// AllInstantiations (reach None or Fixed) or RecordedRows (Dependent).
    pub adl_scope: AdlScope,
}
```

Both lists are sorted and deduplicated. An empty `DependentLost` means the
candidate sets are unchanged.

### 5.2 New lookup entries (`kiln_ast`, projected lookup)

- `adl_lookup_at_end(enclosing, namespaces, associated_classes, name)`: the
  existing `adl_lookup` with the limit at the end of the unit, on either
  view. Friends of associated classes are found as today.
- Block-scope using-directives in `lookup` and
  `lookup_operator_unqualified` (D15).

### 5.3 Table records

None is added by this design. It reads: `found_at_definition`, operator
search records, `SpecRef` and `SubstRef` rows with their `AdlSet`, routes
and route state, substitution key outcomes, the selection-coverage index
(WP-5165), the template-id recognition record (WP-5243) and the reach
record (WP-5249; optional, D13). The rule requires
`-fkiln-written-ref-keys`.

### 5.4 Specification

`spec/ast.md` gains the rule's contract beside the operator rule: sites,
clauses, refusal order, and the statement of D14. The projected-lookup
contract gains the end-of-unit entry and block-scope directives.
`DependentName` remains the answer of the existing queries for these
sites; this query is the way to ask more.

## 6. Why `Ok` is sound

Let the candidate functions of a recorded resolution be `C = Def ∪ A`
(plus member and built-in candidates, which a namespace move does not
touch), and after the edit `C' = Def' ∪ A'`.

1. `C' ⊆ C` as sets of functions: `Def' ⊆ Def` by D5 for whichever member
   is read (twins have equal definition sets, WP-5165), and `A' ⊆ A` by D7
   and D8.
2. Viability, conversion sequences, deduction and constraints of a
   candidate depend on the candidate and on the arguments, both unchanged.
3. The best viable function `F` of `C` is better than every other viable
   candidate, pairwise ([over.match.best]). All of them that remain are in
   `C'`, and `F` is in `C'` by D6, so `F` is the best viable function of
   `C'`.
4. Argument-dependent lookup still runs: `Def'` holds no block-scope
   declaration, class member or non-function (D5 shape).
5. Rewritten candidates are the same functions with the same status
   (D11), so step 3 covers them.
6. A failed resolution has no `F`; D9 makes `C' = C`.
7. A resolution the table did not record is either absent from the unit
   (coverage `Complete`) or excluded by D10.

The risk the design is built around is failing open on argument-dependent
lookup: reporting "nothing gained" because the lookup that would show the
gain was not run. Each such path refuses instead: no associated set
without complete routes, no site-limited set, no reordering session
without the order guard, no unrecorded requirement.

## 7. Cost

Per session, built on first use and kept:

- the selection-coverage index;
- rows by entry: one pass over per-specialization and keyed rows, so a
  site's rows are a slice (the table's by-entry accessors scan);
- projected associated namespaces per `AdlSetId`;
- `(Ā, Ā')` per `(AdlSetId, name)`, and the rewrite-target search per
  `(operator==, namespace)`;
- whether the session keeps source order; the destination namespaces.

Per query: one original and one edited definition lookup per member and
searched name, as the operator rule does today, and work linear in the
site's rows. A pattern instantiated for many argument types that share
associated sets pays for each associated set once per session.

## 8. Refusals

```rust
pub enum DependentSiteRefusal {
    Gained { member, name, decl, found },
    GainedExisting { member, name, decl, found },
    ShapeChanged { member, name, decl: Option<DeclId> },
    SelectedLost { row, selected },
    AdlGained { row, name, decl },
    RewriteTargetChanged { row, eq },
    TemplateIdBasis(TemplateIdParseRefusal),
    NoEvidence(NoEvidenceReason),
}
```

| refusal | trigger |
|---------|---------|
| `Gained` | a key in `Def'(m, n)` not in `Def(m, n)`, not `GainedExisting` |
| `GainedExisting` | same, and the declaration is an unmoved member of a destination namespace that exists in the original unit |
| `ShapeChanged` | `Def'(m, n)` holds a non-function, a block-scope or class-scope declaration, is ambiguous, or finds a new namespace (`decl` absent for the last two) |
| `SelectedLost` | D6 fails for a row |
| `AdlGained` | `Ā'(r, n)` holds a function not in `Ā(r, n)`; for reach `Fixed` also with no row |
| `RewriteTargetChanged` | D11 |
| `TemplateIdBasis` | D12 |
| `NoEvidence` | below |

`NoEvidenceReason`: `NotASite`, `ModulesActive`, `MacroSite`,
`Coverage(CoverageGap)` (includes keys off, unit errors and open groups),
`RoutesIncomplete`, `UnrecordedRequirement`, `Lookup(RequalReason)`,
`RecordMismatch`, `AssociatedSet`, `SourceOrder`,
`FailedResolutionNarrowed`.

`row` identifies a per-specialization row or a keyed row (key and index).

## 9. Test plan

Tests live with the namespace requalification tests of `kiln_driver`. Each
case parses the original unit at `-fclang-compat=19` and `=22` with
`-fkiln-written-ref-keys`, builds the session, asks the query, and
compares the whole result. Each admissible twin also compiles and runs its
edited unit with clang 19 and clang 22 at the stated `-std` and checks the
exit value against the original unit. A refusing twin whose edited unit
shows the change in clang checks that too. `-std=c++20` unless stated.

### 9.1 Required cases

Shorthand: `X` is a class in the candidate's namespace; "holder" is the
function template holding the site; "moves" means its opening goes to the
root `modern`.

| # | fixture | refusing twin | admissible twin |
|---|---------|---------------|-----------------|
| 1 | `legacy::inner` has `f(X, long)` (stays) and `holder` calling `f(t, 0)` (moves) | a global `template<class T> int f(T, int)`: `Gained` (clang: result changes) | no global `f`: `Ok`, definition lost `inner::f` |
| 2 | the same with `operator+(X, long)` and `t + 0` | global `operator+` template: `Gained` | `Ok`, lost `inner::operator+` |
| 3 | `holder` stays in `legacy::inner`; `X` and `f` (the hider) move; | `legacy` has an `f` template: `Gained` | no outer `f`: `Ok`, lost the hider from the definition set |
| 4 | `holder` moves from `legacy` into existing `modern` | `modern` has an `f` template: `GainedExisting` | `modern` has no `f`: `Ok` |
| 5 | fixture 1 | a global variable `f`, a global class `f`, a global class template `f` (three tests): `ShapeChanged` | fixture 1's twin |
| 6 | `holder` has `using namespace util;` (`legacy::util`, stays) before the call; `legacy::inner::f` hides `util::f` | holder moves: `util::f` appears at global scope and is found: `Gained`. With an `f` in `modern`: `GainedExisting`, `util::f` hidden | `util` has no `f`: `Ok` |
| 7 | `legacy` has `f(W)` (stays); `f(X)` and `holder` move, `X` stays; `holder<X>` instantiated | — | `Ok`: definition lost `f(W)`, ADL lost `f(X)` |
| 8 | `holder` first, then `X`, then `f(X)`, each in its own opening of `legacy`; selection found by ADL only | `X` moves, `f` stays: `SelectedLost` (clang: error) | `X` and `f` move: `Ok` |
| 9 | `types::X`; `legacy` has `operator==(X, X)`, then `ne` with `a != b`, then a corresponding `operator!=(X, X)` in a later opening; `ne<X>` selects the rewritten `operator==` (the `operator!=` is after the template and `legacy` is not associated) | the `operator!=` opening moves, `operator==` stays: `RewriteTargetChanged` | `operator==` and `operator!=` stay together: `Ok` |
| 10 | `legacy::endian` has `read<V, A>(const void*, order)` (stays) and `readNext` calling `read<V, A>(p, o)` (moves) | `-std=c++17`: `TemplateIdBasis`. C++20 with a global `read` template: `Gained` | C++20, no global `read`, instantiated with an `order` argument: `Ok`. Also uninstantiated: `Ok` with no rows |
| 11 | `holder` declared and then defined, both with `requires (ok(T{}))`; rows are recorded on the first declaration only | global `ok` template: `Gained` | `Ok`. Both members are queried in both twins and must return equal results |
| 12 | fixture 1 | (a) a module unit; (b) the call written through a macro body; (c) keys off; (d) a site in a member variable template; (e) an open group (a declaration of the name between the two declarations of case 11): each `NoEvidence` with its reason | — |

Case 9 has no oracle difference: clang applies the `operator!=` search of
[over.match.oper]/4 to reversed candidates only, so it selects the
non-reversed rewritten `operator==` on both sides of the split, and the
query still refuses because the status the standard assigns has changed.
A second test makes the change visible: `types::X`, `types::Y`,
`operator==(Y, X)` and `ne` (`a != b` on `X`, `Y`, selecting the reversed
rewritten candidate) move from `legacy` into an existing `modern` that
declares `operator!=(Y, X)` after the template: `RewriteTargetChanged`,
and clang rejects the edited unit. Its admissible twin has no such
`operator!=`, or one with other parameter types.

For case 10 in C++17 clang accepts the edited unit with an extension
warning; the oracle check for that twin uses `-pedantic-errors`.

### 9.2 Adversarial cases

Each has a refusing and an admissible form unless it can only refuse.

- **Candidate after the template** (two-phase): `f(X)` declared after
  `holder`, selected from the body by ADL. Moving `f` away from `X` is
  `SelectedLost`; a test asserts the candidate is in `Ā` (a site-limited
  lookup would miss it).
- **Signature site**: `-> decltype(f(t))` with a candidate declared after
  the first use. In-place session: answered. Cut-and-paste session whose
  candidate is past the edit front: `NoEvidence(SourceOrder)`.
- **Loss flips a failure**: `g(X, long)` in `N`, `g(X, char)` in
  `N::inner`, `pick(T t, int) -> decltype(g(t, 0), 1)` in `N::inner` against
  a fallback overload; the call is ambiguous and the fallback is chosen.
  Moving `pick` away loses `inner::g` and the first overload is chosen:
  `NoEvidence(FailedResolutionNarrowed)`. The same with a deleted best
  match.
- **Requirement in a body**: `if constexpr (requires { g(t); })` with a
  failing `g`: `NoEvidence(UnrecordedRequirement)`; the same requirement
  in a requires-clause and in a concept body is answered from its failure
  row.
- **Hidden friend**: selection is a friend of `X` found through the
  associated class; `X` moves: `Ok`. A friend of a class template
  specialization.
- **Type moves next to an existing function**: `X` moves into `modern`,
  which has an `f` template: `AdlGained`.
- **Inline namespaces**: `X` in an inline namespace, candidate in the
  enclosing namespace and the reverse; the split separates them:
  `SelectedLost`; kept together: `Ok`. The projected associated set must
  be closed over the inline namespace set of the edited view.
- **Using-declaration**: the definition set finds `impl::u` through
  `using impl::u;`. The using-declaration moves with the holder: `Ok`,
  same key. It stays behind: lost from the definition set, `Ok` only if
  ADL still selects; an `Ordinary`-only selection is `SelectedLost`.
- **Namespace-scope using-directive** exposing a new function after the
  move: `Gained`.
- **Block-scope**: a directive in a sibling block (not visible); a
  block-scope declaration of the name: `NoEvidence`.
- **Operators**: `a < b` selecting through `operator<=>`; a built-in row
  (`ne<int>`) beside class rows; a member `operator+` selected while a
  non-member is lost: `Ok`; a non-member gained: `Gained` or `AdlGained`.
- **Packs**: a fold over `hf(t)` with arguments from two namespaces, one
  of which loses its candidate: `SelectedLost` naming that row.
- **Default template argument**: `class = decltype(g(T()))`, resolved and
  failed.
- **Reach**: `(f)(t)` with an overloaded `f` (`None`); a call whose
  arguments are not type-dependent (`Fixed`), uninstantiated, with a
  function arriving in the fixed associated namespace: `AdlGained` without
  a row.
- **Not a site**: `T::f(t)`, `t.f()`, a member call in a class template.
- **Determinism**: a unit with two refusal causes reports the one D16
  puts first, from every member.

### 9.3 Property check

For every admissible fixture the edited unit is parsed by Kiln with keys
and its rows for the group are compared with the original rows: same
selections, same failures. This is the rule's claim checked by the
compiler it is about.

## 10. Limits

These refuse `NoEvidence` in this version:

- sites that are not D1 sites, among them implicit member calls in class
  templates and dependent overload sets used other than as a callee;
- any requires-expression site outside a constraint or a concept body
  (D10), including requires-expressions in default arguments, alias
  templates and variable initializers;
- any loss on a failed resolution (D9), although a loss that cannot
  change the failure (no viable candidate before or after) would be
  admissible with the failure reason;
- reordering sessions for rows whose candidates are not all before the
  edit front (D8);
- modules, unanswerable macro sites, every coverage gap of WP-5165;
- a site in a function with a block-scope declaration of the name, or a
  using-directive whose block is not shown to enclose the site;
- a definition set found through a dependent base or an unresolved
  using-declaration.

Outside the rule's claim: instantiations the unit does not perform when
the reach is `Dependent`; default arguments added by a later redeclaration
of a candidate that the move separates from the first declaration (the
declaration-scope rule of the session answers for the candidate's own
declarations).
