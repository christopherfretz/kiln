# WP-5269: synthetic using-declarations in a namespace counterfactual

Status: design. Builds on the exact positional lookup (`NamespaceLookupAt`),
the in-place split view (`OpeningSplit`), placement certification
(`placement_admissible`, spec/ast.md §4.3.1), the using-declaration
insertion check (`using_decl_admissible`, WP-5215) and the using-declaration
routes (`using_declaration_routes`, WP-5214). It names in §5.5 what it
assumes from two works that are not yet available: the terminal of a
using-declaration chain (`using_terminal`) and the refined routes.

## 1. Problem

A namespace split leaves some declarations in the old namespace and puts
the others in a new one. A retained declaration that names a moved function
without a qualifier no longer finds it:

```cpp
namespace legacy {
  template <class T> int impl(T, T);                              // moves to ::dest
  template <class T> int combine(T a, T b) { return impl(a, b); } // stays
  int plain() { return impl(1, 2); }                              // stays
}
```

After the split, `impl` is `::dest::impl`. The edit can respell each use.
It can instead insert one statement at the start of the retained part:

```cpp
namespace dest { template <class T> int impl(T, T); }
namespace legacy {
  using ::dest::impl;                                             // the forwarder
  template <class T> int combine(T a, T b) { return impl(a, b); }
  int plain() { return impl(1, 2); }
}
```

and leave the uses as written. The second form is the only one available
when the use is a dependent call that must keep its spelling, an operator
expression, or a name written in text the edit may not touch.

Today a session cannot express the second form. The statement does not
exist in the unit, so no lookup of the session sees it. Measured on the
fixture above in a split session whose cut is between `impl` and `combine`:

| question | answer today | how known |
|----------|--------------|-----------|
| `plain`'s call as written (`respell_admissible`, 0 components, target the unit) | `QualifierUnstable` | dump read |
| the same call, projected respelling | `Ok([dest])` | dump read |
| `combine`'s dependent call, any query | `DependentName` | dump read |
| a retained `legacy::impl(1, 2)` as written | `QualifierUnstable` | dump read |
| unqualified lookup of `impl` at `plain`'s call | `NotFound` | dump read |
| `::dest::impl` looked up at the cut | `Found([impl])` | dump read |
| `::dest::impl` looked up before `impl`'s declaration | `NotFound` | dump read |
| argument-dependent lookup of `impl` in `legacy` / in `dest` at the call | `[]` / `[impl]` | dump read |
| any lookup that meets a real using-declaration of the searched name in a split holder | `Unanswerable(shadow)` | dump read, code-proved (`OpeningSplit::direct`, `collect_direct_entry`) |
| a call through a real using-declaration in an unedited unit | row `found` is the `UsingShadow`, `entity` its target | dump read |

This design adds the statement to the counterfactual. It defines

```rust
// kiln_ast::ns_lookup
pub struct SyntheticUsing<'a> {
    pub file: FileId,
    pub offset: u32,
    pub scope: NsRef,
    pub qualifier: &'a [Symbol],
    pub name: DeclName,
}

// kiln_driver
impl<'a, 'c> RequalSession<'a, 'c> {
    pub fn with_forwarders(
        self,
        forwarders: &[SyntheticUsing<'_>],
    ) -> Result<Self, ForwarderRefusal>;
}

pub fn forwarder_admissible(
    session: &RequalSession<'_, '_>,
    forwarder: &SyntheticUsing<'_>,
) -> Result<ForwarderPreview, ForwarderReason>;
```

`forwarder_admissible` answers whether the statement can be inserted and
what it brings. A session built by `with_forwarders` answers every query it
answers today as if the statements were part of the edited unit.

## 2. Terms

- **Forwarder**: one `SyntheticUsing`. It stands for the statement
  `using ::q1::…::qn::name;` inserted at byte `offset` of `file` (D1).
- **O**: the insertion point, as a location of the unit.
- **S**: `scope`, the namespace of the edited program that the statement
  is a member of. In a split session `NsRef::Real(n)` is the retained part
  of `n` and `NsRef::New(i)` a destination.
- **D**: the namespace `::q1::…::qn` of the edited program.
- **Brought set** `B(f)`: the declarations the using-declarator names
  ([namespace.udecl]/1), fixed at O (D3).
- **Counterpart** `C(S)`: the namespace of the original unit that S is a
  part or a copy of: `n` for `NsRef::Real(n)`, the split namespace for a
  split destination. A namespace made by `new_ns` has none (Q1).
- **Restoring**: `f` is restoring when every member of `B(f)` was, in the
  original unit, found in `C(S)` by the own-set search of `name` at O (D9).
  The forwarder then gives back to S, from O on, names the original
  namespace had from O on.
- **Own set**: what one namespace contributes to a search for one name at
  one position, inline namespaces included when the search includes them
  (`ExactEdges::own_with_inline`).
- **Declarative row**: a written reference that is a declarator-id, the
  name of an explicit specialization or instantiation, or the name in a
  friend declaration (`Redecl`, `SpecTarget`, friend `Elaborated`).

Compilers named below are clang 19, clang 22, GCC 14 and GCC 16 in C++20
mode. "All agree" means the four gave the same result. §11 lists the facts
by number (C1…); a decision cites the facts it rests on.

## 3. Decisions

**D1. A forwarder is one statement with a fixed spelling.** The text is
`using`, then `::`, then every component of `qualifier` followed by `::`,
then the name, then `;`. The qualifier is always rooted and is never
empty. A component is a namespace name of the edited program (a new or
renamed namespace is named by its new name). An unrooted spelling is not
offered: a namespace nested in S with the name of `q1` captures it (C40),
and the rooted spelling costs two bytes. `name` is an identifier, an
operator-function-id or a literal-operator-id. A conversion-function-id, a
template-id ([namespace.udecl]/5, C36), a constructor or destructor name
is refused with `Unproved(NameForm)`.

**D2. The statement is a lookup overlay. Nothing is added to the AST.**
The overlay is a value owned by one `NamespaceLookupAt`. It holds, per
forwarder, O, the boundary side (D6), S, `name` and `B(f)`. It is consulted
in one place, where a namespace's own set is read (D4). No declaration id
is created, no lookup table of the `Ast` is written, no written-reference
row is added, and no cache shared between sessions is touched: the
`Ast`, the `SourceManager`, the preprocessing record and the session's
`original` lookup are read only. A session that carries forwarders is a
new session value (D13). The same overlay serves the split view and the
counterfactual view, because both read own sets through
`ExactEdges::own_with_inline`.

**D3. The brought set is the result of the using-declarator's own lookup
at O, and it is frozen.** `B(f)` is what qualified lookup of `name` in D
finds at O in the edited program without `f` ([namespace.udecl]/1; the
locus of a using-declarator is immediately after it, [basic.scope.pdecl]/4).
It is computed once, by the positional lookup the session already has, with
the qualifier rooted, at a site limit at O. Consequences, each as the
compilers behave:

- a function declared in D after O is not brought, whether the later use
  is an ordinary call (C6, C10) or found by argument-dependent lookup in S
  (C13); [namespace.udecl]/9 Note 4 states it;
- a later redeclaration or definition of a brought function is the same
  entity and is reached (C14); a later explicit specialization of a
  brought template is used (C12); a default argument that precedes O is
  used (C16);
- a default argument or default template argument added by a
  redeclaration after O is used by GCC and not by clang (C11, C15, C17).
  The note of [namespace.udecl]/9 says it is considered. Because the two
  disagree, a forwarder whose brought function gains one after O is
  refused with `Unproved(LaterDefault)` (D10).

An entry of `B(f)` is a declaration id of the unit: the declaration of
the entity that lookup returns at O. The overlay stores entities; a lookup
that returns one returns the redeclaration visible at its own limit
(`View::raw_before`), as it does for a declaration found directly.

**D4. One injection point: the own set of S.** When a search reads the own
set of a holder `h` for a name `n` at a limit `l`, the overlay adds the
brought declarations of every forwarder with `S = h` (or S in the inline
namespace set of `h`, when the search includes inline namespaces),
`name = n`, visible at `l` (D5), for lookup kinds that accept functions
(`Ordinary`, `All`). For the other kinds (`Tag`, `Type`, `Namespace`,
`Nested`) a forwarder contributes nothing, because it brings only
functions (D10). Every positional lookup reads own sets through this
function, so each of them sees the statement with no rule of its own:

| lookup | effect of a visible forwarder in S | facts |
|--------|------------------------------------|-------|
| unqualified, from S or a namespace nested in S (`unqualified_split`, `View` walk) | the name is found in S; the walk stops there, so declarations of enclosing namespaces are hidden | C1, C5, C7, C8 |
| qualified into S (`qualified_split`) | found; the search does not go on to S's using-directives ([namespace.qual]) | C9, C42 |
| through a using-directive that nominates S | found as a member of S | C41 |
| through S as a member of an inline namespace set | found | C43, C22 |
| operator, unqualified (`lookup_operator_unqualified`) | as unqualified; an operator forwarder hides operators of enclosing namespaces | C30, C35 |
| argument-dependent (`adl_lookup`, `adl_candidates_at`) | found when S, or a namespace whose inline set holds S, is an associated namespace | C18, C22, C31 |
| `operator!=` search for a rewritten `==` (`direct_namespace_lookup`, [over.match.oper]/4) | found, so the rewritten candidate is dropped | C33 |
| template-name recognition of `name<` | found as a template | C47 |

**D5. A forwarder is visible to a limit when O precedes it.**

- `LookupLimit::Site(site)`: visible when O is before the site's location
  in translation-unit order. A token that starts at O is after the
  statement. When the site is at O on a segment boundary, the test is the
  one inserted using-directives use: a site that belongs to the segment
  that ends at O does not see a statement that starts the next segment.
- `LookupLimit::EndOfTu`: every forwarder is visible.
- `LookupLimit::Decl(_)` and `LookupLimit::BeforeDeclIndex(_)`: these
  limits order by declaration, and the statement has no declaration. A
  search with one of them, for a kind that accepts functions, that reads
  the own set of an S holding a forwarder of the searched name refuses
  with `NsViewError::Forwarder(index)`.

Two forwarders at one offset are inserted in slice order; the later one's
own lookup sees the earlier one. A forwarder and an inserted
using-directive at one offset: the directives come first.

The gate needs no rule for templates. A name in a template body is looked
up at its own location for the definition context
([temp.res.general]/1), so a forwarder before the template is in the
definition-time set (C1, C30) and one after it is not (C2, C32, C48);
a non-dependent name in a template before O keeps its binding (C48). A
body written inside a class before O does not see it, an out-of-class
body after O does (C49). Argument-dependent lookup for a dependent call
runs again per instantiation and reads associated namespaces as they are
at the point of instantiation: a forwarder in an associated namespace
that follows the template is found (C3, C23), and for a use that fixes
the result in a signature it must precede that use (C24). Which location
a caller uses for the instantiation context is the caller's rule
(the dependent-site certification of WP-5250 uses the end of the unit);
this design only guarantees that the overlay answers by position.

**D6. `scope` selects the side of a segment boundary.** The statement
must be a member of S in the edited program. `forwarder_admissible`
derives the namespace of the edited program at O (`OpeningSplit::site_scope`
in a split view, the placement's opening mapped through the view
otherwise). Away from a segment boundary it must equal S. On a boundary
between two segments with different namespaces, S must be one of the two
and selects `BoundarySide::EndsSegment` or `StartsSegment`. Anything else
is `Placement(ScopeMismatch)`. In the fixture of §1, O is the cut and S is
`legacy`, so the statement starts the retained segment.

**D7. Classification gives a forwarded declaration the scope S.** Tag
hiding and ambiguity ([basic.lookup.general]/4, `scope_for_hiding`) read
the scope of the declaration a search found. A real using-declaration is
classified by the scope of its shadow. A forwarded declaration is
classified with scope S: a brought function hides a class of the same name
declared in S, before or after O (C27, C39). `ExactEdges::classify` gets
the forwarded candidates with their S and uses it in its scope closure.
When one classification holds the same declaration both directly and
through a forwarder, the two routes name one entity and the result is one
entry, not an ambiguity (C21); if a class or enumeration of the name is a
candidate of that same classification the scope of the entry would decide
its hiding, and the lookup refuses with `NsViewError::Forwarder(index)`.

**D8. A result says which entries came through a forwarder.**
`PositionedLookup` gains `forwarded: Vec<Forwarded { decl, forwarder }>`,
one element per entry of `found` that was reached only through a
forwarder. `NsLookupEntry` is unchanged: such an entry has
`decl == found`. The entry lists returned by `adl_lookup` and
`direct_namespace_lookup` carry no marker; their callers are call and
operator checks, for which the route does not matter (D11).

**D9. Only restoring forwarders are admitted.** For every `b` in `B(f)`:
the original unit's own-set search of `name` in `C(S)` at O, inline
namespaces included, finds the entity of `b`. Otherwise
`Unproved(NotRestoring { decl })`. The reason is the lookups no row
records: a range-based `for`, a structured binding, an operator expression
made by the implementation, a substitution after the end of the pattern.
For a restoring forwarder the own set of S with the forwarder, at every
position, holds no brought entity that the own set of `C(S)` did not hold
at the same position in the original unit, with the same scope for hiding
(§6, 1). Such a lookup can therefore not gain a candidate from the
statement. A forwarder that introduces a name S never had can; proving
that it does not is the occurrence proof of `using_decl_admissible` and is
out of scope here (Q2). Both directions of a split are restoring: a
forwarder in the retained part naming a moved function (C1) and one in a
destination naming a retained function (C44).

**D10. Verdicts of `forwarder_admissible`, in this order.** The first
failing check is returned.

1. *Observer.* The unit has the evidence `using_decl_admissible` requires
   (no errors, delivered tokens, written references, no modules, C++):
   else `Unproved(Observer)`. S inside `std`: `Unproved(StdScope)`.
2. *Placement.* `placement_admissible_with_base` at `(file, offset)`:
   else `Placement(Boundary(reason))`. A certified boundary is a member
   boundary of a namespace opening or of the unit; the inside of a class,
   a function or a linkage block is refused there. D6: else
   `Placement(ScopeMismatch)`.
3. *Spelling.* Name form (D1). Every identifier-like token of the
   statement (`using`, each component, `operator`, an identifier name, a
   literal suffix) is looked up with `Ast::macro_state_at` at O: defined
   as a macro, `MacroSpelling(symbol)`; unknown state,
   `Unproved(MacroState(symbol))`; poisoned, `Unproved(Poisoned(symbol))`.
4. *Qualifier.* Every component resolves, from the global namespace of
   the edited program at O, to a namespace and not to an alias or a class:
   a component that names nothing is `NamesNothing` (C45); any other
   failure is `Unproved(Qualifier)`.
5. *The name.* The lookup of D3. A refusal of the view is
   `Unproved(Lookup(error))`. `NotFound` is `NamesNothing` (C4, C45).
   `Ambiguous` is `Unproved(AmbiguousName)` (C46).
6. *Kinds.* An entry that is not a function or a function template
   (after its using-declaration chain, 7) is `NotFunction { decl }`. This
   covers variables, types, class templates, enumerators, concepts and
   namespaces ([namespace.udecl]/6, C28). Compilers accept a variable
   and a class (C29); they are refused because hiding, elaborated type
   specifiers and conflicts work differently for them (Q4).
7. *Chain.* An entry found through a real using-declaration of D is
   resolved with `using_terminal` (§5.5); its `steps` are the
   using-declarations passed (C37). If that interface is not available or
   refuses, `Unproved(Chain { decl })`. An entry found through another
   forwarder is `Unproved(ThroughForwarder { index })`.
8. *Own member.* A brought entity that is a member of S's inline
   namespace set in the edited program: `Unproved(OwnMember { decl })`.
   The statement would be valid and change nothing (C38).
9. *Restoring.* D9.
10. *Conflict.* [namespace.udecl]/10: a declaration named by a
    using-declaration that inhabits S must not potentially conflict
    ([basic.scope.scope]/6) with a declaration whose target scope is S,
    before or after the statement, in any opening (C25, C26). One
    conflicting function refuses the whole statement, even when the other
    brought functions are distinct and the conflicting one is never called
    (C50, C51). For a restoring forwarder the only declarations that can
    conflict are declarations of a brought entity itself that the edited
    program still has in S (§6, 3). They are, for each brought entity `e`:
    - a redeclaration or definition of `e` in a part of S (C26, C52);
    - an unqualified friend declaration of `e` in a class of S (C53, C54);
    - a block-scope declaration of `e` in a function of S (C55: GCC
      refuses, clang accepts);
    - an unqualified explicit specialization or explicit instantiation of
      a brought template in S (C56, C57: not a conflict in the sense of
      [namespace.udecl]/10, but ill-formed in at least one compiler).

    The first such declaration in unit order is `Conflict { with }`. The
    scan reads the participating declarations the session already lists
    for `split_redeclarations(e)`; a declaration it cannot place on a side
    is `Unproved(Lookup(..))`. A function or function template of the
    name that the edit moves into S from a namespace other than `C(S)`
    (possible only in a placement session) is outside the argument of §6,
    3: `Unproved(MovedIn { decl })`.
11. *Later defaults.* A redeclaration of a brought entity that follows O
    and specifies a default argument or a default template argument:
    `Unproved(LaterDefault { decl })` (D3).
12. *Other using-declarations.* A real using-declaration of `name` held
    in S or its inline set: `Unproved(RealUsing { decl })`. The split view
    does not answer lookups that meet one, and two using-declarations that
    bring corresponding functions are well-formed but make every call
    ambiguous (C58), or disagree between compilers when one names a
    variable (C59). Another forwarder of the session with the same S and
    `name` whose brought set is not the same: `Unproved(OtherForwarder
    { index })`. A forwarder identical to an installed one is admitted and
    brings nothing new (C60).
13. *Routes into S.* An inserted using-directive of the session that
    nominates S from outside the openings of `C(S)`:
    `Unproved(InsertedDirectiveRoute)` (§6, 2).

`Ok(ForwarderPreview { placement, brought })`: `placement` is the
`Placement` of step 2; `brought` holds, in declaration order, one pair per
brought function: the declaration of the terminal entity visible at O, and
the `steps` of 7 from the nominated name to it (empty when D declares it).

**D11. A call or a use that finds an entity through a forwarder finds
that entity.** The session compares the after-edit found set of a row with
the original found set by `FoundKey`. A forwarded entry becomes a new key
`FoundKey::Forwarded(entity, forwarder)`, which is equal to no original
key. The comparison then treats it by the role of the row:

- **Any row that is not declarative and not a using-declaration's name**
  (an expression name, a callee, an address-of operand, a template
  argument, a qualified name's member step, an operator, a literal
  suffix): the key is read as the entity's direct key `Decl(entity,
  entity)`. A function named through a using-declaration is the same
  function in overload resolution, as an address and as a template
  argument (C61), with ordinary and argument-dependent lookup together
  (C21), and a namespace-scope using-declaration does not suppress
  argument-dependent lookup (C71; [basic.lookup.argdep]/1 lists what
  does).
- **A declarative row**: forwarded keys are removed from the after-edit
  set before the existing comparison. A declarator-id, an explicit
  specialization and a friend declaration cannot name a function through
  a using-declaration ([dcl.meaning.general]/3: the declaration must
  correspond to one nominable in the namespace, [basic.scope.scope]/7;
  C62, C56, C57, C54). The row then certifies exactly when it would
  without the forwarder; a declarator of an overload that stays in S
  beside a forwarder of a different overload is unaffected (C63, C64,
  C65), and a friend declaration that names D directly is unaffected
  (C66).
- **The name of a real using-declaration** (`RefRole::UsingDecl`): a
  forwarded key in the after-edit set refuses the row
  (`QualifierUnstable`). Compilers accept it (C67, C68), but the set that
  using-declaration then brings is a second-order forwarder (Q3).

"The call finds `impl` through it" therefore means: the after-edit lookup
at the call's site returns `impl`'s declaration with a `forwarded` mark,
and the row's found set equals the original one.

**D12. What each session query answers with forwarders installed.**

| query | change |
|-------|--------|
| `respell_admissible`, `respell_admissible_written`, `requal_admissible` | D11. The as-written test (0 components, target the unit) of a retained unqualified or `legacy::`-qualified use of a brought function passes. |
| `respell_admissible_projected`, `projected_respell_target` | the target is unchanged: a using-declaration does not change which namespace owns the entity. The returned path is still valid. A client that wants the as-written answer asks the as-written test. |
| operator and literal-suffix rows (`requal/operator.rs`) | D4 rows 5 to 7 through `lookup_operator_unqualified`, `adl_lookup`, `direct_namespace_lookup`. |
| unqualified calls (`requal/adl_call.rs`) | D4 through `lookup` and `adl_candidates_at`. |
| `template_id_parse_admissible` | D4 row 8. |
| declarator queries (`respell_member_declarator_admissible`, `respell_namespace_declarator_admissible`, in-place variants) | D11, declarative. |
| `split_nominee_emptiness`, `split_directive_pair_independence` | a namespace that holds a forwarder is not empty for the forwarder's name. Where these read own sets through `own_with_inline` nothing is to do; where they scan declarations they add the installed forwarders of the namespace (plan step 9). |
| `retained_namespace_lookup`, `respelled_directives` | namespace-kind lookups: no forwarded entries (D4). Unchanged. |
| `projected_owner`, `projected_ref_owner`, `projected_namespace`, `split_redeclarations`, `split_ref_redeclarations`, `tag_refusal_at`, `language_linkage_record`, `header_site`, `renamed_headers`, `unplaced_members`, `split_reopen_chain` | do not read function own sets. Unchanged. |
| `placement_certificate` and the macro-landing state | certificates depend on after-edit lookups: recomputed (D13). |
| `using_declaration_routes` | reads the unedited unit and does not know forwarders. Unchanged. |

**D13. `with_forwarders` consumes the session and returns a new one.**
It checks each forwarder with `forwarder_admissible` against the session
that holds the ones before it, in slice order, and stops at the first
refusal (`ForwarderRefusal { index, reason }`). It then installs the
overlay on the edited lookup (`NamespaceLookupAt::with_synthetic_usings`,
a consuming builder like `with_dangling_directives`). State is handled by
kind:

- *Carried over*: the borrowed inputs, `original`, the header plan, the
  reopen chains, the unplaced members, the placements, and the caches
  computed from the unit alone (`qualifier_successors`, `qualified_frames`,
  `macro_frames`, `written_template_scopes`,
  `mangled_signature_positions`, `written_ref_coverage`, `boundary_cache`,
  `cast_operand_boundaries`, `direct_call_callee_locs`, and the
  `starts`, `redefined`, `in_expansions` tables of the landing state).
- *Reset*: everything computed from after-edit lookups: `sig_memo`,
  `retained_use_memo`, and the `certificates` and `queries` maps of the
  landing state.
- *Inside the lookup*: every memo of `NamespaceLookupAt`, `View` and
  `OpeningSplit` that stores the result of a search or of a conflict
  check is cleared at install, because the admission lookups filled them
  without the overlay. The implementer lists each interior-mutable field
  of the three types in the change description with "cleared" or the
  reason it does not depend on an own set. The default is cleared.

A cache is never keyed by forwarder. One session has one fixed forwarder
set; a different set is a different session. A session built with
`RequalSession::new` from an `NsCounterfactual` whose `synthetic` is not
empty runs the same admission when its edited lookup is first built and
refuses every query with `RequalReason::Forwarder` when one fails; the
client that wants the reason calls `forwarder_admissible`.

**D14. The view layer answers; the driver certifies.** A
`NamespaceLookupAt` built directly from a counterfactual with `synthetic`
entries, or with `with_synthetic_usings`, answers lookups as if every
statement were well-formed. It checks only what it needs to answer: S
exists in the view, O resolves to one location, the name form, the
brought lookup succeeds and finds functions only (`InvalidSynthetic(index)`
otherwise). Placement, macros, restoring, conflicts and later defaults are
the driver's (`forwarder_admissible`), because they need the preprocessing
record, the original lookup and the split's participating declarations.
`RequalSession` never holds an unchecked forwarder.

**D15. A forwarder needs an ordered view.** O and the brought
declarations must have a place in the edited program's declaration order:
a split session, or a counterfactual whose moved declarations have
placements. A declaration moved by `add` alone has no place; the lookup of
D3 then refuses and the verdict is `Unproved(Lookup(..))`.

## 4. Algorithm

```
forwarder_admissible(session, f):
  observer evidence, std guard                      → Unproved(Observer | StdScope)
  (placement, base) := placement_admissible_with_base(f.file, f.offset)
                                                    → Placement(Boundary(r))
  O := base.with_offset(f.offset)
  side := side of O for f.scope (D6)                → Placement(ScopeMismatch)
  name form (D1)                                    → Unproved(NameForm)
  for each identifier-like token t of the statement:
    macro_state_at(t, O)                            → MacroSpelling(t) | Unproved(MacroState(t) | Poisoned(t))
  E := session.edited_lookup()        // holds the forwarders installed before f
  resolve f.qualifier from the global namespace at O in E
                                                    → NamesNothing | Unproved(Qualifier)
  r := E.lookup(O with side, opening, f.qualifier, rooted, f.name, All)
                                                    → Unproved(Lookup(e)) | NamesNothing | Unproved(AmbiguousName)
  brought := []
  for each entry (decl, found) of r, in declaration order:
    if r marks it forwarded                         → Unproved(ThroughForwarder)
    steps := [] if found is not a using-shadow, else using_terminal(found)
                                                    → Unproved(Chain)
    if decl is not a function or function template  → NotFunction
    if decl's entity is a member of S's inline set in E
                                                    → Unproved(OwnMember)
    if session.original.own(C(S), f.name, O) lacks decl's entity
                                                    → Unproved(NotRestoring)
    brought.push((decl, steps))
  for each (decl, _) in brought:
    if a declaration of decl's entity targets S in E (D10.10)
                                                    → Conflict { with }
  a function of f.name moved into S from outside C(S)
                                                    → Unproved(MovedIn)
  for each (decl, _) in brought:
    if a redeclaration after O specifies a default  → Unproved(LaterDefault)
  real using-declaration of f.name held in S        → Unproved(RealUsing)
  installed forwarder with the same S and name and another brought set
                                                    → Unproved(OtherForwarder)
  inserted directive nominating S from outside C(S) → Unproved(InsertedDirectiveRoute)
  Ok(ForwarderPreview { placement, brought })

own set of holder h for name n at limit l (ExactEdges::own_with_inline):
  c := the view's own set, as today
  for each installed forwarder f with f.name == n and
      (f.S == h, or inline is searched and f.S is in h's inline set):
    if kind does not accept functions: continue
    if l is Decl or BeforeDeclIndex: refuse Forwarder(f); continue
    if not visible(f, l) (D5): continue
    for each b in f.brought:
      c.raw.push(raw_before(b, l)); c.via.push((b, f))
  return c
```

## 5. Records and interfaces

### 5.1 `kiln_ast`

```rust
pub struct SyntheticUsing<'a> { file, offset, scope, qualifier, name }   // §1

pub struct NsCounterfactual<'a> {
    // existing fields
    /// Using-declarations the edit inserts, with their positions.
    pub synthetic: &'a [SyntheticUsing<'a>],
}

pub struct Forwarded { pub decl: DeclId, pub forwarder: u32 }

pub struct PositionedLookup {
    // existing fields
    pub forwarded: Vec<Forwarded>,
}

pub enum NsViewError {
    // existing variants
    /// The synthetic using-declaration cannot be placed or names no functions.
    InvalidSynthetic(u32),
    /// The search meets a synthetic using-declaration it cannot order or classify.
    Forwarder(u32),
}

impl NamespaceLookupAt<'_, '_> {
    pub fn with_synthetic_usings(self, synthetic: &[SyntheticUsing<'_>]) -> Result<Self, NsViewError>;
    pub fn synthetic_brought(&self, forwarder: u32) -> &[DeclId];
}
```

`synthetic` is a slice like the other fields, so the type stays `Copy`
and `NsCounterfactual::NONE` stays a constant; `is_empty` includes it.
A split session passes `NONE` and installs its forwarders with the
builder. Internally: `SyntheticOverlay { items: Vec<Installed>, by_name:
HashMap<(NsRef, DeclName), Vec<u32>> }`, `Installed { at: Loc,
starts_segment: bool, scope: NsRef, name: DeclName, brought:
Box<[DeclId]> }`, a field `synthetic: Option<Box<SyntheticOverlay>>` of
`NamespaceLookupAt`, and `via: Vec<(DeclId, u32)>` on `ExactCandidates`.

### 5.2 `kiln_driver`

```rust
pub struct ForwarderPreview {
    pub placement: Placement,
    pub brought: Vec<(DeclId, Vec<UsingDeclarationStep>)>,
}

pub struct ForwarderRefusal { pub index: usize, pub reason: ForwarderReason }

impl RequalSession<'_, '_> {
    /// The forwarders installed, in order, with what each brings.
    pub fn forwarders(&self) -> &[InstalledForwarder];
}
```

`FoundKey` gains `Forwarded(DeclId, u32)` (crate-private).
`RequalReason` gains `Forwarder` (D13).

### 5.3 Table records

None. A forwarder is not a declaration and has no written reference.

### 5.4 Specification

`spec/ast.md` §4.3.1 gains, where it specifies the counterfactual and the
exact positional lookup, the overlay: D2 to D8 as rules, with the table of
D4. Where it specifies the session it gains `with_forwarders`,
`forwarder_admissible`, D9 to D13 and the refusal table of §8. A
`changelog.d` entry names the two public functions.

### 5.5 Assumed interfaces

- **Terminal of a using-declaration chain** (not on the main branch):

  ```rust
  pub fn using_terminal(ast: &Ast, sm: &SourceManager, found: DeclId)
      -> Result<UsingTerminal, UsingRouteUnknown>;
  pub struct UsingTerminal { pub entity: DeclId, pub steps: Vec<UsingDeclarationStep> }
  ```

  Given a using-shadow, the declaration it finally names and the
  using-declarations passed, outermost first. Used once, in D10.7. If the
  landed interface differs, only that step adapts. Without it, a chained
  entry is `Unproved(Chain)` and `steps` is always empty; nothing else in
  this design depends on it.
- **Refined using-declaration routes**: not called. Only the existing
  type `UsingDeclarationStep { decl, key }` is reused for `steps`.
  Q3 would need a route step that stands for a forwarder.
- **Using-declarations in a split holder**: today the split view refuses
  them. D10.12 refuses on that ground. If a later change makes the split
  view recompute them, D10.12 can narrow to the cases C58 and C59.

## 6. Why `Ok` and an installed forwarder are sound

1. *No gain at any position.* Let `f` be installed, restoring, with
   scope S. At a limit before O the overlay adds nothing (D5). At a limit
   after O it adds `B(f)` to the own set of S. Each member was found by
   the original own-set search of `C(S)` at O (D9), so by every original
   search of `C(S)` at a later limit. The scope used for hiding is S in
   the edited program and `C(S)` in the original, which is the scope the
   original declaration had. So the own set of S with forwarders holds no
   brought entity, and hides nothing, that `C(S)` did not at the same
   position.
2. *No new route.* A search of the edited program reads the own set of S
   where the original program's search read the own set of `C(S)`: S
   keeps the name, the parent, the inline status and the associated
   classes of its part of `C(S)`. The one construct that lets a search
   reach S from a place that did not reach `C(S)` is a using-directive
   the edit inserts; D10.13 refuses those that are not inside `C(S)`'s
   own openings, where every site originally searched `C(S)` first.
3. *No other conflict.* A declaration `x` of the edited program that
   targets S and potentially conflicts with a brought `b` corresponds to
   it ([basic.scope.scope]/4). Correspondence depends on the two
   declarations' names and signatures, not on their namespaces. `x` was
   in `C(S)` in the original unit, because a declaration moved into S
   from elsewhere is refused (D10.10), and so was `b` (D9). There
   two corresponding declarations that are not the same entity are
   ill-formed, and a unit with errors is refused (D10.1). So `x` declares
   `b`'s entity, and D10.10 lists every form such a declaration can take.
   The one case outside this argument is S's inline set against S itself,
   which is not a conflict at the declaration (C69) and shows as an
   ambiguous found set at a use.
4. *The set is the compiler's set.* `B(f)` is computed by the lookup the
   compiler runs for the using-declarator, at its locus, in the edited
   view (D3). Later declarations are excluded by the limit. The one
   documented compiler difference about later declarations is refused
   (D10.11).
5. *Each row is still proved.* An installed forwarder changes no verdict
   by itself. A row certifies only if its after-edit found set equals its
   original one, where a forwarded entry counts as its entity for uses
   and counts as absent for declarators (D11). A forwarder that hides a
   declaration the original found, or that makes a set ambiguous, changes
   the found set and the row refuses as it does for any edit.
6. *Lookups without a row.* By 1 and 2 they gain nothing from a
   forwarder. What they lose through the move itself is what the session
   accounts for without forwarders; a forwarder only returns members of
   the original set.
7. *Nothing shared is written.* D2 and D13.

## 7. Cost

Admission: one placement check, one macro-state lookup per token, one
qualified lookup, one original own-set lookup, and a scan of the
redeclarations of each brought entity. Linear in the redeclarations of the
brought entities.

Lookup: with no forwarder the overlay field is `None` and the own-set
path is unchanged. With forwarders, one hash probe on `(holder, name)`
per own-set read, then at most the brought count. The inline-set case
probes once per member of the set, as the own-set read already walks it.

Memory: per forwarder, a location, two namespace references, a name and
the brought ids. Building a session with forwarders rebuilds the caches
D13 resets; a client that tries many forwarder sets on one base session
pays that per set (Q7).

## 8. Refusals

```rust
pub enum ForwarderReason {
    Placement(ForwarderPlacement),
    NamesNothing,
    Conflict { with: DeclId },
    NotFunction { decl: DeclId },
    MacroSpelling(Symbol),
    Unproved(ForwarderUnproved),
}
pub enum ForwarderPlacement { Boundary(PlacementReason), ScopeMismatch }
pub enum ForwarderUnproved {
    Observer, StdScope, NameForm, MacroState(Symbol), Poisoned(Symbol),
    Qualifier, Lookup(NsViewError), AmbiguousName,
    Chain { decl: DeclId }, ThroughForwarder { index: u32 },
    OwnMember { decl: DeclId }, NotRestoring { decl: DeclId },
    MovedIn { decl: DeclId },
    LaterDefault { decl: DeclId }, RealUsing { decl: DeclId },
    OtherForwarder { index: u32 }, InsertedDirectiveRoute,
}
```

| refusal | trigger | step |
|---------|---------|------|
| `Placement(Boundary(r))` | the offset is not a certified namespace member boundary | D10.2 |
| `Placement(ScopeMismatch)` | the edited program's namespace at O is not `scope` | D6 |
| `MacroSpelling(s)` | a token of the statement is a macro name at O | D10.3 |
| `NamesNothing` | a qualifier component or the name finds nothing at O | D10.4, D10.5 |
| `NotFunction { decl }` | a brought declaration is not a function or function template | D10.6 |
| `Conflict { with }` | a declaration of a brought entity still targets S | D10.10 |
| `Unproved(..)` | every case this design does not prove; listed in D10 | D10 |

Refusal by default, in one list. Each of these is `Unproved` or a lookup
refusal, never a guess:

- a name that is not an identifier, operator-function-id or
  literal-operator-id;
- an unrooted qualifier, a qualifier through an alias, a class as
  qualifier;
- a brought declaration reached through an unnamed namespace or a
  using-directive of D (compilers accept both, C70, C73; neither is
  restoring);
- a brought function that was not in `C(S)` at O; an S with no
  counterpart;
- a using-declaration chain without `using_terminal`; a chain through
  another forwarder;
- a function of the name moved into S from another namespace;
- a default argument or default template argument added after O;
- any real using-declaration of the name in S;
- two forwarders of one name in one S with different sets;
- a limit that orders by declaration;
- the same declaration reached directly and through a forwarder beside a
  tag of the name;
- the name of a real using-declaration that would resolve through a
  forwarder;
- an unordered view (`add` without placement);
- an inserted using-directive that opens a new route into S.

## 9. Implementation plan

Two changes. The first is complete and testable alone.

**Change A: the overlay (`kiln_ast`).**

1. `crates/kiln_ast/src/ns_lookup.rs`: `SyntheticUsing`,
   `NsCounterfactual::synthetic`, `is_empty`, the two `NsViewError`
   variants, `Forwarded`.
2. `crates/kiln_ast/src/ns_lookup_synthetic.rs` (new): `SyntheticOverlay`,
   `Installed`, `visible(&Installed, LookupLimit, &SourceManager) -> bool`
   (D5, sharing the boundary test with `OpeningSplit::edges`), `build`
   (D14: resolve O, the side, run the brought lookup, check kinds).
3. `crates/kiln_ast/src/ns_lookup_exact.rs`: field `synthetic` on
   `NamespaceLookupAt`; `with_synthetic_usings`; `synthetic_brought`;
   every constructor that takes a counterfactual installs `cf.synthetic`;
   `ExactCandidates::via` and its `extend`; the injection in
   `ExactEdges::own_with_inline` after both branches (split and view);
   `ExactEdges::classify`: scope closure and the double-route rule (D7);
   `PositionedLookup::forwarded` filled where `ExactMatch` becomes a
   `PositionedLookup`; the cache clearing of D13.
4. `crates/kiln_ast/src/ns_lookup_split.rs`: a helper that gives the
   namespace and side for `(Loc, NsRef)` (D6) from `site_scope`; nothing
   in `direct` or `collect_direct_entry` changes.
5. Tests, `crates/kiln_ast/tests/ns_lookup_synthetic.rs`: one test per
   row of the table in D4 and per bullet of D5, each with the forwarder
   before and after the site; D7 (function hides class; double route);
   `InvalidSynthetic` cases.

**Change B: admission and the session (`kiln_driver`).**

6. `crates/kiln_driver/src/requal/forwarder.rs` (new):
   `forwarder_admissible`, the types of §5.2 and §8, the checks of D10 in
   order. Reuse: `placement_admissible_with_base`, the macro-state loop
   and the `std` guard of `using_decl.rs` (move both to a shared private
   module), `split_redeclarations` for D10.10, the default-argument
   records read by `requal/default_args.rs` for D10.11.
7. `crates/kiln_driver/src/requal.rs`: `RequalSession::with_forwarders`,
   `forwarders`; `edited_lookup` admits `cf.synthetic`; `FoundKey::Forwarded`;
   `positioned_found_set` emits it from `PositionedLookup::forwarded`;
   `check_after_found_set` applies D11 by role; `RequalReason::Forwarder`
   and its place in `lookup_refusal`.
8. `crates/kiln_driver/src/requal/operator.rs`, `adl_call.rs`,
   `template_id.rs`: every place that builds a found set from a
   `PositionedLookup` goes through `positioned_found_set` or applies the
   D11 reading for uses.
9. `crates/kiln_driver/src/requal/split.rs`: emptiness and independence
   queries count a forwarder as content for its name (D12).
10. `crates/kiln_driver/src/lib.rs`: exports.
11. Tests, `crates/kiln_driver/tests/ns_requal_in_place/forwarders.rs`:
    §10.
12. `spec/ast.md`, `changelog.d/wp-5269.md` (§5.4).

Size: change A about 650 lines of code and 600 of tests; change B about
1100 lines of code, 1300 of tests and 200 of specification. About 3900
lines in all.

## 10. Test plan

Every test runs in both compatibility modes. `legacy` is the split
namespace, `dest` the destination; "the cut" separates a moved first part
from a retained second part unless a row says otherwise; the forwarder is
`{cut, legacy, [dest], name}`.

### 10.1 Required cases

| # | fixture | refusing twin | admissible twin |
|---|---------|---------------|-----------------|
| 1 | §1's fixture | forwarder offset before `impl`'s declaration (a second cut): `NamesNothing` | at the cut: `brought = [impl]`, no steps; `plain`'s call as written `Ok([])`; lookup at `combine`'s call finds `impl`, forwarded |
| 2 | `operator+(A, int)` moves; retained `int g() { return A{} + 0; }` | without forwarders the operator row refuses | forwarder for `operator+`: the operator row certifies as written |
| 3 | `operator""_k` moves; retained `4_k` | without: the suffix row refuses | with: certifies |
| 4 | `f(int)` and `f(char)` move; a redeclaration `int f(char);` stays | `Conflict { with: the retained redeclaration }` | the redeclaration moves too: `brought = [f(int), f(char)]` |
| 5 | function template `t` moves; a retained redeclaration of it | `Conflict` | no retained redeclaration: admitted |
| 6 | `f(int)` moves; `f(char)` and a function template `f` stay | — | admitted; the retained declarators certify; a call `f(0)` finds all three |
| 7 | forwarder before a retained template's definition, call `impl(a, b)` with a dependent argument | forwarder after the definition: definition-context lookup at the call is `NotFound` | before: `Found`, forwarded |
| 8 | as 7, argument of a class of `legacy` | — | forwarder after the definition: `adl_lookup` in `legacy` at the end of the unit finds `impl`; at the call site it does not |
| 9 | a token of the statement is an object-like macro at the cut | `MacroSpelling(dest)` | the macro is defined after the cut: admitted |
| 10 | offset inside a function body; inside a class; inside an `extern "C"` block | `Placement(Boundary(..))` (three tests) | at the member boundary |
| 11 | `scope` is `dest` at a position inside a retained segment | `Placement(ScopeMismatch)` | `scope` is `legacy` |
| 12 | the moved name is a variable; a class; a class template | `NotFunction` (three tests) | a function beside them under another name |
| 13 | forwarder in `legacy` naming a function of an unrelated namespace | `Unproved(NotRestoring)` | naming the moved function |
| 14 | reverse direction: retained `keep` first, moved caller second, forwarder `{cut, dest, [legacy], keep}` | a third, moved segment precedes `keep` and the forwarder is in it: `NamesNothing` | at the cut after `keep`: admitted; the moved call certifies as written |
| 15 | the moved function is redeclared after the cut with a default argument | `Unproved(LaterDefault)` | the default is on the first declaration |
| 16 | `legacy` holds a real `using other::f;` | `Unproved(RealUsing)` | no such declaration |
| 17 | retained class with `friend int f(int);` for the moved `f` | `Conflict { with: the friend }` | the friend names `::dest::f`: admitted, friend row certifies |
| 18 | retained function with a block-scope `int f(int);` | `Conflict` | no block declaration |
| 19 | retained `template <> int t<char>(char);` for the moved template | `Conflict` | the specialization moves |
| 20 | qualified definition `int legacy::f(int) {}` at global scope, as written | the declarator row refuses (`QualifierUnstable`) | the row respelled `dest::f` certifies; a qualified definition of a retained overload certifies as written |
| 21 | a class `f` declared in `legacy`, function `f` moved | a retained `sizeof(f)` row refuses (the function hides the class) | a retained `struct f` row and a call `f(0)` certify |
| 22 | a global `f(long)`; the forwarder placed after the first retained function | a retained call between the cut and the forwarder refuses as written (it now finds only the global one) | a retained call after the forwarder certifies |
| 23 | retained `using legacy::f;` in a third namespace | the using-declaration's row refuses | a retained call `legacy::f(0)` certifies |
| 24 | `dest` holds the function through `using origin::f;` | without `using_terminal`: `Unproved(Chain)` | with it: `brought = [(origin::f, [the using-declaration])]` |
| 25 | two forwarders for one name at one cut | different sets: `Unproved(OtherForwarder)` at index 1 | the same forwarder twice: admitted |
| 26 | a session built from `NsCounterfactual { synthetic, .. }` with a refused forwarder | every query: `RequalReason::Forwarder` | with an admitted one: the same answers as `with_forwarders` |
| 27 | `operator==(B, A)` stays, `operator!=(B, A)` moves; a retained `==` expression whose rewritten-candidate search ([over.match.oper]/4) read that `operator!=` | forwarder for `operator!=` placed after the expression: the row refuses (the reversed candidate appears) | placed before it: certifies |
| 28 | retained `impl<char>(a)` in a template | without forwarders: template-id parse refuses | with: `template_id_parse_admissible` certifies |
| 29 | placement session: `legacy::f(int)` moves out to `dest`, `other::f(int)` moves into `legacy` | `Unproved(MovedIn)` | `other::f` does not move |
| 30 | the name is a conversion-function-id; a template-id | `Unproved(NameForm)` (two tests) | `operator+` |
| 31 | the qualifier names a namespace alias of `dest`; a class | `Unproved(Qualifier)` (two tests) | the namespace itself |
| 32 | `dest` reaches two different entities of the name through two using-directives | `Unproved(AmbiguousName)` | one of the directives removed, the function declared in `dest` |
| 33 | the forwarder names a function that stays in `legacy` (`using ::legacy::f;` in `legacy`) | `Unproved(OwnMember)` | the function is on the other side |
| 34 | a second forwarder in a third part names the first one's scope | `Unproved(ThroughForwarder)` | it names `dest` |
| 35 | the plan inserts `using namespace legacy;` in an unrelated namespace | `Unproved(InsertedDirectiveRoute)` | the directive is inside the moved part |
| 36 | the scope is inside `std` (a user specialization namespace reopened) | `Unproved(StdScope)` | outside `std` |
| 37 | a counterfactual that moves the function by `add` without a placement | `Unproved(Lookup(..))` | the same move with a placement |
| 38 | a unit with an error; a unit without written references | `Unproved(Observer)` | the complete unit |
| 39 | `#pragma GCC poison dest` before the cut; a header whose macro state at the cut is unknown | `Unproved(Poisoned)`; `Unproved(MacroState)` | neither |

### 10.2 Adversarial cases

- a forwarder at a segment boundary with each `BoundarySide`, a site at
  the boundary on each side;
- a forwarder in an inline namespace of `legacy`, searched from `legacy`
  and from outside;
- a using-directive elsewhere that nominates `legacy`, before and after
  the cut;
- a nested split: the forwarder in a nested namespace's retained part;
- the same header in two units with different macro states at the cut;
- a later overload in `dest` after the cut: not in `brought`, and a
  retained call that selected it refuses;
- a forwarder whose brought function is also reachable directly through a
  using-directive at the same level: one entry, not ambiguous; with a
  class of the name present: `Forwarder`;
- no mutation: the answers of a base session are identical before and
  after a `with_forwarders` session is built from a copy of its inputs,
  and the `Ast` declaration and lookup-table counts are unchanged.

### 10.3 Property check

For each fixture of 10.1 with an admissible twin, write the edited unit
as text with the real statement inserted, compile it with kiln, and
compare, for every retained row of the name, the row's recorded entity
with the session's answer: a certified row names the same entity in the
edited unit; a refused row is allowed to differ.

## 11. Compiler behaviour

Each fact is an original unit and the same unit with the real statement
inserted. All four compilers agree unless a line says otherwise.

| # | fact |
|---|------|
| C1 | forwarder before a template: its dependent call with non-class arguments resolves to the brought function |
| C2 | forwarder after the template: the same call is an error (not in the definition context, not found by ADL) |
| C3 | forwarder after the template, argument of a class of S: found by ADL at instantiation |
| C4 | forwarder before the function is declared in D: error, no such member |
| C5 | a call before O keeps its meaning; a call after O finds the brought function, which hides a global overload |
| C6 | an overload added to D after O is not found through the forwarder |
| C7 | the brought function hides a function of the enclosing namespace |
| C8 | a namespace nested in S finds it |
| C9 | `S::name` after O finds it; before O it is an error |
| C10 | a call through the forwarder does not select an overload declared in D after O |
| C11 | default argument added in D after O: GCC uses it; clang reports too few arguments |
| C12 | explicit specialization added in D after O: used through the forwarder |
| C13 | overload added to D after O is not found by ADL in S |
| C14 | definition after O of a function declared before O: called |
| C15 | default template argument added after O: GCC uses it, clang does not |
| C16 | default argument on a redeclaration before O: used |
| C17 | as C11 with the call resolved by ADL: the same split |
| C18 | S is an associated namespace: ADL finds the brought function |
| C19 | S is not associated: no effect |
| C20 | a using-declaration of a type does not make its namespace associated |
| C21 | found by ordinary lookup and by ADL in the same call: one candidate, no ambiguity |
| C22 | the class is in an inline namespace of S, or the forwarder is in an inline namespace of the class's namespace: ADL finds it |
| C23 | template defined before O, instantiated after: ADL finds it |
| C24 | a call in a trailing return type must be preceded by the forwarder at the point of use |
| C25 | a function of S with the same parameter list declared before O: error at the using-declaration |
| C26 | the same declared after O, in another opening: error at that declaration |
| C27 | a class of the same name in S: no error; the function hides it |
| C28 | the name is a namespace: error |
| C29 | the name is a variable, a class, or a function with a class: accepted |
| C30 | operator forwarder before a template with a dependent operand: found |
| C31 | operator forwarder in the operand's namespace: found by ADL |
| C32 | operator forwarder after the template, operand not of S: error |
| C33 | `operator!=` forwarder in the namespace of the `operator==`: the reversed candidate is no longer used |
| C34 | an operator of S with the same parameters: error |
| C35 | operator forwarder hides a global operator for later expressions in S |
| C36 | a template-id as the name: error |
| C37 | D holds the name as a using-declaration of a third namespace: the function is found |
| C38 | a using-declaration naming a member of its own namespace: accepted, no effect |
| C39 | a class of the name declared in S after O: accepted; `struct name` and a call both work |
| C40 | unrooted spelling with a namespace of D's name nested in S: error; rooted: accepted |
| C41 | a using-directive nominating S: an unqualified call finds the brought function |
| C42 | `S::name` with a forwarder does not reach a function of a namespace S nominates |
| C43 | forwarder in an inline namespace of S: found from S unqualified and as `S::name` |
| C44 | forwarder in D naming a function of S (reverse): found |
| C45 | D is first opened after O: error |
| C46 | the qualified name is ambiguous in D: error |
| C47 | `name<char>(a)` unqualified: parses and resolves with the forwarder, error without |
| C48 | a class template member body before O binds a non-dependent call without the forwarder; one after O with it |
| C49 | a member function body inside the class before O does not see it; an out-of-class body after O does |
| C50 | two functions brought, one conflicts with a function of S: error |
| C51 | the same when the conflicting function of S is declared later and never called: error |
| C52 | a redeclaration through the name in S adding a default argument: error |
| C53 | a friend function defined in a class of S with the same signature: error |
| C54 | `friend int f(int);` naming the brought function, unqualified or `S::`-qualified: error |
| C55 | block-scope `int f(int);` in a function of S: GCC error, clang accepts |
| C56 | explicit specialization of the brought template by its name in S, or as `S::name`: clang error; GCC accepts the qualified form only |
| C57 | explicit instantiation likewise: clang error for both forms; GCC error unqualified, accepts qualified |
| C58 | two using-declarations bringing functions with the same parameters: accepted; a call is ambiguous |
| C59 | a using-declaration of a variable, then one of a function of that name: clang accepts, GCC error |
| C60 | the same entity named by two using-declarations in S: accepted, calls resolve |
| C61 | address of the function, the template as a template argument, an explicit template-id call: same results through the forwarder |
| C62 | qualified definition `int S::f(int) {}` of the brought function: error |
| C63 | qualified definition of an overload that stays in S, beside the forwarder: accepted |
| C64 | friend redeclaration of an overload that stays: accepted |
| C65 | explicit specialization of a template that stays, beside a forwarder of a different template: accepted |
| C66 | `friend int ::D::f(int);` in a class of S: accepted |
| C67 | `using S::f;` in a third namespace: resolves through the forwarder |
| C68 | a block-scope `using S::f;`: likewise |
| C69 | a function with the same parameters in an inline namespace of S: accepted at the declaration; calls are ambiguous |
| C70 | D holds the function in an unnamed namespace: found |
| C71 | ordinary lookup finds the forwarder: ADL still adds the functions of other associated namespaces, and a better one is selected |
| C72 | D holds the function in an inline namespace: found |
| C73 | D reaches the function through its own using-directive: found |

For reference, outside the restoring case (Q2): two functions conflict
when their parameter lists are equal after adjustment (top-level `const`,
array to pointer, aliases) whatever the return type; a function and a
function template never do; two function templates conflict when
template-head, parameters and return type are equivalent (an abbreviated
template equals its long form) and not when the head length, the return
type or the trailing requires-clause differs; a variable or a class
template of the name conflicts; the terminal of a chain conflicts like a
direct name; an `extern "C"` function declared in both namespaces is one
entity. All four agree on each.

## 12. Open questions

- **Q1. A forwarding namespace made by the edit.** A rename leaves no
  namespace with the old name; a client may want `namespace legacy {
  using ::dest::f; }` as a new namespace. A `new_ns` namespace has no
  counterpart, so D9 refuses. *Default: refuse.* Extension: define the
  counterpart of a new namespace as the renamed namespace whose original
  path equals the new one's path.
- **Q2. Forwarders that are not restoring.** *Default: refuse.* The
  general conflict rules are recorded at the end of §11; the missing part
  is the proof for lookups without rows, which `using_decl_admissible`
  has for an unedited unit.
- **Q3. A real using-declaration that names through a forwarder.**
  *Default: its row refuses* (D11). Admitting it needs a route step for
  a forwarder and the recomputation of that using-declaration's set.
- **Q4. Types and variables.** *Default: `NotFunction`.*
- **Q5. Later default arguments.** *Default: refuse in both
  compatibility modes*, since a unit must mean the same under both
  compilers.
- **Q6. Reporting.** *Default: the first refusal in the order of D10.*
  A client that wants every conflict calls `split_redeclarations` per
  brought entity.
- **Q7. Many forwarder sets on one base session.** *Default: one session
  per set* (D13). If measurement shows the reset caches dominate, share
  the carried-over caches behind `Rc`.
- **Q8. A forwarder at global scope.** *Default: allowed* when restoring
  (a global function moved into a namespace by placement); the `std`
  guard does not apply to it.

## 13. Limits

- Functions and function templates only; namespace scope only.
- One name per statement; no pack, no `typename`, no `using enum`.
- The statement's bytes, its line and any effect on later locations are
  the client's edit; this design certifies the declaration and the
  lookups, as `using_decl_admissible` does.
- A forwarder does not repair uses before O.
- Modules and units with errors are refused.
