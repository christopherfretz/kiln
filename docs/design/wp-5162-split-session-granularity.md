# Split sessions refuse per declaration and per spelling (WP-5162)

Status: design. Section 9 settles namespaces opened by a macro (WP-5176).
A prototype of sections 2.2, 3, 9.2 and 9.3 with its tests is in
`wp-5162-split-session-granularity.prototype.diff` beside this note.

Terms. `T` is the unit as written. A *plan* is the argument of
`RequalSession::with_split_segments`: per lexical opening of the renamed
namespace, half-open segments that are `Retained` or `Moved`. `T'` is the
unit after the client applied the plan and its respellings. `P` is the
projection of the plan (`NamespaceLookupAt::with_split_segments`,
`OpeningSplit`): the namespaces of `T'` with every declaration of `T` placed
in one of them. `N` is the renamed namespace (`legacy`), `N'` the namespace
its moved parts form (`acme`). "As written" is `respell_admissible(session,
row, 0, Real(tu), false)`: keep the spelling.

The running example, rule `legacy` to `acme`, `R` and its members stay, `m`
moves:

```cpp
namespace legacy {
template<class T> struct R { static int h; int f(); struct I { static int k; }; enum E { e0 }; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
template<class T> int R<T>::f(){return h;}
template<class T> int R<T>::I::k=0;
int m(){ R<int> r; return g(r)+R<int>::h+r.f()+R<int>::I::k+R<int>::e0; }
}
template struct legacy::R<char>;
int u(){ return legacy::R<long>::h + legacy::m(); }
```

## 0. Decisions

1. A split session refuses to build only when the plan cannot be written,
   so that no `T'` exists. Missing evidence about one declaration is never a
   session refusal.
2. A member that writes no text needs no placement evidence. The
   definition of a static data member instantiated for a class template
   specialization is listed in the namespace of its pattern and has no
   extent; the scan that refused the session skips it. A member of an
   implicit instantiation (a hidden friend of `R<int>`) is placed where the
   template is written.
3. A member that does write text and whose side cannot be proved is
   *unplaced*. The session builds, lists it, and refuses exactly the queries
   whose lookups would have to place it (rule S, section 2.4).
4. A refusal about the edit of one opening stays a session refusal, always
   names that opening and a file location, and the client pins the opening
   by leaving its root opening out of the plan. The session never pins by
   itself: which declarations move is the client's input.
5. A namespace opened by a macro is cut like any other: the cuts are file
   text between its members, and the close and reopen are written in file
   text from the names of the declarations (rule M, section 9.2). The name
   of a root opening that a macro delivers is renamed once, where it is
   written, when every copy of that token is the name of an opening the
   plan renames (rule H, section 9.3). What stays refused names the opening
   and a file location, and can be pinned.
6. A call that ran argument-dependent lookup is certified as written by
   comparing candidates: every candidate of the edited call is a candidate
   of the written call, and the selected function is still a candidate.
   `g(r)` in the example answers `Ok([])` as written.
7. A hidden friend has no qualified spelling: its owner query answers
   `NotNamespaceMember` whether its class is a template or not (it answered
   `NoEvidence` for a class template in a cut opening).
8. The explicit instantiation at global scope stays as written. Its
   evidence is its own two rows. The members it instantiates need none.
9. One projection, one session-build function, one lookup path. Nothing in
   this design adds a second way to compute a lookup of `T'`. It touches the
   directive rules K-1 and K-2 in three places (section 5).
10. Operator expressions and literal suffixes keep `NoNameToken`. The
    candidate rule of decision 6 fits them; that is a package of its own.

## 1. The gap

### 1.1 What refuses, ingredient by ingredient

Each row is the example reduced to one ingredient, with a moved `m` that
uses it and a single cut before `m`. Results are identical at compat 19 and
22.

| ingredient | session build | answers that matter |
|---|---|---|
| class template alone | builds | `R` in `m`: as written `QualifierUnstable`, projected `legacy` |
| explicit instantiation outside the namespace | builds | `legacy` and `R` rows certify as written |
| hidden friend of a class template | builds | `g(r)` as written `HiddenEntity`; owner `NoEvidence` |
| hidden friend of a plain class | builds | `g(r)` as written `HiddenEntity`; owner `NotNamespaceMember` |
| out-of-class member function definition | builds | declarator rows certify as written |
| out-of-class static data member, instantiated | **refused `NoEvidence`** | none |
| static member of a nested class, instantiated | **refused `NoEvidence`** | none |
| member enumerator | builds | handled through the `R` qualifier row |
| explicit instantiation and a static member | **refused `NoEvidence`** | none |
| opening held by a macro, cuts in file text between its members | **refused `InsideMacroInvocation`** | none |
| opening held by a macro, moved whole | **refused `InsideMacroInvocation`** | none |
| opening held by a macro, left out of the plan | builds | as for a plain opening |

The whole example refuses for the out-of-class static data member and
would, once built, still answer `HiddenEntity` for `g(r)`. The two refusals
of a macro-held opening are a separate gap with its own section (9).

### 1.2 Why the session refuses

`build_split_session` runs `validate_no_straddle` over every lexical member
of every opening the plan cuts. The scan proves that no boundary cuts a
declaration, and it refuses the session with `NoEvidence` when a member has
no extent, a reversed extent, or belongs to another module unit.

The definition of a static data member instantiated for a specialization
(`R<int>::h`, from `template<class T> int R<T>::h=0;`) is a redeclaration
lexically in the namespace of its pattern. It has no extent row, because it
writes no text, and none of the scan's exemptions covers it: it is not
implicit, and it is a *member* of a specialization, not a specialization.
One use of `R<int>::h` anywhere in the unit therefore refuses every cut of
the opening that holds the pattern. An explicit instantiation of the class
does the same without any use, with member kind explicit instantiation.

A census of namespace members without an extent (class templates with
static, inline, const and templated static members, member templates,
nested member classes and enumerations, explicit and partial
specializations, explicit instantiation declarations and definitions,
variable and function templates, structured bindings, lambdas, anonymous
unions, aliases, concepts, deduction guides, linkage specifications,
unnamed and inline namespaces) finds, beyond what the scan already skips
(implicit declarations and implicit specializations), only this kind.

### 1.3 Why no site was named

The refusal carried `opening` and `decl`, but `boundary: None` and the first
segment of the opening, and the location of `decl` is the name in the
pattern: the instantiated variable shares it. A client that reports a
refusal by its boundary had nothing to show. For the macro-held opening the
boundary was the macro location of the brace, which is not a place in a
file.

### 1.4 Why `g(r)` refuses

Every unqualified call with a recorded argument-dependent set answers
`HiddenEntity` as written, in every kind of session: the as-written check
compares one lookup set, and an argument-dependent call has two sources of
candidates. The qualified form is certified since WP-5135; the kept form
never was. A hidden friend has no qualified form ([namespace.memdef]/3;
clang: "no member named 'g' in namespace 'legacy'"), so the call had no
certifiable spelling at all.

The owner query answered `NoEvidence` for the friend of a class template
because `OpeningSplit::decl_scope` walks the friend's lexical contexts up to
the implicit instantiation `R<int>`, which has no text to place.

## 2. The contract

### 2.1 Three kinds of failure

A plan can fail in three ways, and each gets its own granularity.

- **The plan cannot be written.** A boundary cuts a declaration, lies in a
  macro expansion, a header that must be renamed is delivered by a token
  that has another use (9.3), the tiling has a hole, an added directive has
  no admissible site. No `T'`
  exists, so no spelling of it can be certified. The session refuses and
  names the opening (section 2.5).
- **No evidence is needed.** The declaration writes no text. No boundary
  can cut it and it is placed with what it was instantiated from (2.2).
- **Evidence about one declaration is missing.** `T'` exists, but the side
  of declaration `d` cannot be proved. The session builds and `d` is
  unplaced (2.3, 2.4).

### 2.2 Declarations that write no text (rule E)

`validate_no_straddle` skips a member `d` when

    decl_extents.rows_of(d) is empty
    and member_spec_info(first(d)) exists with kind != ExplicitSpecialization

That is a member of a class template specialization declared by
instantiation, implicit or through an explicit instantiation of the class.
An explicit specialization of a member (`template<> int R<short>::h = 7;`)
writes text, has an extent and is scanned as before.

`OpeningSplit::decl_scope` maps an implicit instantiation to its template at
every step of its lexical walk, not only at the declaration asked about. A
member of `R<int>` (the hidden friend `g`, a nested class) is then placed in
the segment that holds `template<class T> struct R`. The rule already
applied to the instantiation itself; it now applies to what the
instantiation contains.

Both are sound for the same reason: an instantiated declaration belongs to
its class, the class is placed with its template, and the template's own
text is scanned in its own right.

### 2.3 Unplaced members (rule D)

The remaining `NoEvidence` arms of the scan (no extent after rule E, a
reversed extent, a member owned by another module unit) no longer refuse
the session. The scan records the member:

```rust
pub struct UnplacedMember { pub opening: DeclId, pub decl: DeclId }
impl RequalSession { pub fn unplaced_members(&self) -> &[UnplacedMember]; }
```

and placement has one definition. `decl_scope` is the only function that
assigns a declaration to a part, so the conditions move into it: a member of
a cut opening that is owned by another unit, has no file span or has a
reversed one answers `NsViewError::Unanswerable(d)`. The driver scan and the
projection call the same span function, so they cannot disagree about which
members are unplaced.

Two things stay session refusals:

- a boundary that a declaration straddles (`UnsupportedForm`, with the
  boundary and the declaration): the plan is wrong, and the client moves the
  cut;
- an unplaceable nested *opening*: the namespaces of `P` are built from the
  openings, and a namespace tree with an opening on an unknown side is not
  a projection.

### 2.4 Which spellings stay answerable (rule S)

A query about a row is answered from a bounded set of projection lookups:
the lookups of the row's name from its scopes in `T` and in `P`, the lookups
that resolve the proposed qualifier, the projected owner of the entity, and
the directive edges those lookups walk. Every one of them places each
declaration it considers by calling `decl_scope` before it uses it, and a
placement that fails refuses the lookup (`View::refuse`). So:

- **S1.** An unplaced declaration named `n` in `N` refuses every lookup of
  `n` that searches `N` or `N'`: it may be a candidate in either part.
- **S2.** An unplaced redeclaration, explicit specialization or partial
  specialization of entity `e` leaves the owner of `e` undefined: every row
  that denotes `e` refuses, as written and respelled.
- **S3.** An unplaced using-declaration refuses as S1 for its name. An
  unplaced using-directive refuses every lookup that walks the directives
  of the namespace it is written in.
- **S4.** A row written inside an unplaced declaration (a use in the body
  of an unplaced function) has no scope in `P` and refuses.

Every other query is answered exactly as if the member were placed. A
lookup of another name never consults the member, so its result is the same
for either side the member could be on; the certificate holds for both.

A spelling that depends on an unplaced member never certifies, because the
dependence can only be through one of these lookups and the lookup refuses
before a result exists. The refusal is `NoEvidence` on the row. No new
reason is added.

This is the existing behaviour of the projection. The design removes the
eager scan result that made it unreachable.

### 2.5 Openings (rule O)

A refusal about the edit of one opening is a session refusal. It carries

- `opening`: always. `map_view_error` returns no opening for the errors it
  does not list; it names the root opening of the first segment instead.
- `boundary`: a location in a file. A brace or keyword held by a macro is
  named by the start of its expansion.
- `decl`: the declaration, when one is the cause.

**Pinning.** `with_split_segments` treats an opening the plan does not
describe as wholly `Retained`. To pin opening `O`, the client removes every
segment of the root opening that contains `O` (and that root from
`edited_openings`) and builds again. The build before the projection is plan
validation only, so a retry costs no lookup.

Pinning changes which declarations move, in this unit and therefore in
every unit that names them. That is why the session does not pin on its
own: it would certify spellings of a program the client is not writing, and
an added directive or another opening's plan could stop being valid without
the client knowing why.

**What is answerable while an opening is unproven.** Nothing: with an
unwritable plan there is no `T'`. After pinning, everything is answered in
the pinned program. The alternative, a session that builds with every member
of the opening unplaced, is consistent with rule S (each answer would hold
for every side those members could take) but answers questions about no
program in particular, and the client has to change the plan in any case.

**Macro-held openings.** An opening whose header or braces come from a
macro builds when it is left out of the plan or described by one `Retained`
segment, and other openings of the same namespace can move. Cuts inside it
and the rename of its header are section 9. Their refusals follow this
rule: the opening, and the file location of the invocation concerned.

## 3. Argument-dependent calls as written

### 3.1 The hidden friend after the move

In `T'`, `m` is in `acme` and calls `g(r)` with `r` of type
`::legacy::R<int>`.

1. The argument has the same type in `T` and `T'`: the row `R` is respelled
   to the same entity on its own certificate.
2. The associated entities of a call are computed from the argument types
   ([basic.lookup.argdep]/3), so they are the same entities: `R<int>`.
3. A function declared by a friend declaration in an associated class is
   found by argument-dependent lookup whatever namespace the call is in
   ([basic.lookup.argdep]/4.2). The friend is a member of the class
   definition, which stays with its template in `legacy`. So `g` is a
   candidate in `T'`.
4. Ordinary unqualified lookup of `g` from `acme` finds nothing, as it did
   from `legacy`: the friend is not visible to it ([namespace.memdef]/3).
   The namespace of `R` after the edit is the retained `legacy`, which
   declares no `g` either.
5. The candidates of the edited call are therefore `{g}`, the candidates of
   the written call, and overload resolution selects `g` with the same
   conversions.

Clang 19 and 22 compile the edited program and it returns the same value.
Both reject `::legacy::g(r)`, and both keep selecting the friend when `acme`
declares an unrelated `g(...)`.

### 3.2 The rule

The row is a non-dependent unqualified call whose callee is an identifier
written outside a macro, in a unit without modules (`adl_call::is_adl_call`),
its routes are complete and unambiguous, its argument-dependent set is
recorded with bringers, and its lookup runs in one scope.

Let `X` and `X'` be the ordinary unqualified lookup sets of the name at the
call in `T` and in `P`. Let the *associated namespaces after the edit* be
the projected owners of the recorded bringers, each taken at its outermost
enclosing class, closed under the inline namespace rule
([basic.lookup.argdep]/3). Let `A'` be the union of the searches of those
namespaces at the call, without using-directives. The friends `Fr` of the
associated classes are the same in `T` and `T'` (3.1, steps 2 and 3). The
candidates are

    C  = X  + A  + Fr        (written)
    C' = X' + A' + Fr        (edited)

The call is certified as written when

1. `X'` holds only functions and function templates. Anything else
   suppresses argument-dependent lookup in `T'` ([basic.lookup.argdep]/1).
   Block and class scopes are the same in `T` and `T'`, and the recorded set
   proves the lookup ran in `T`, so only namespace scope has to be checked.
2. Every entry of `X'` and of `A'` is in `C`: it is in `X`, or a namespace
   of the written associated set declares it (or names it in a
   using-declaration) before the call. The second proof is the one WP-5135
   uses.
3. The selected function `F` is in `C'`: one of its recorded routes is a
   friend route, or `X'` finds it for an ordinary route, or the search of
   the part that owns it after the edit finds it for a namespace route.
4. The default-argument rule of WP-5135 holds for `X'` and each search of
   `A'` (`default_args::check_default_argument_scope`).

Then `C'` is a subset of `C` that contains `F`. `F` is better than every
other viable candidate of `C` ([over.match.best]/2), a relation between two
candidates and the arguments that no third candidate enters, so it is
better than every other viable candidate of `C'`, with the same conversions
and the same deduction for every template candidate. Equality of the two
sets is not needed, and removing candidates cannot make a call ambiguous.

`A'` is computed by the qualified lookup of the name in each associated
namespace of `P`. Qualified lookup returns the search without
using-directives when that search finds something, and may add
declarations reached through using-directives when it finds nothing
([namespace.qual]/2). The extra entries are checked like the others, so the
over-approximation only adds refusals. A dedicated query on the projection
(the search `own` already performs, bounded by the call) removes them; see
step 6.

Refusals:

- `QualifierUnstable` when condition 1, 2 or 3 fails: the spelling cannot
  be kept. The client asks for the qualified form, which WP-5135 certifies
  when the selected function has one.
- `HiddenEntity`, as before, when the rule does not apply: a callee from a
  macro, an operator-function-id, a unit with modules, incomplete routes,
  no recorded bringers, a lookup in more than one scope, an associated
  namespace without a name.
- the default-argument refusal of condition 4, and any refusal of a lookup
  under rule S.

The rule is stated over the session's two lookups and `projected_owner`, so
it holds for every kind of session, not only split ones.

### 3.3 What the session answers for `g(r)`

- as written: `Ok([])`. `X`, `X'` and the search of the retained `legacy`
  are empty, and `F` has a friend route.
- `projected_ref_owner`: `NotNamespaceMember`.
- any qualified spelling: `NotNamespaceMember`. None exists.

Twins, each with the edited source compiled by clang 19 and 22:

| case | as written | clang on the kept spelling |
|---|---|---|
| the example | `Ok([])` | compiles, same value |
| class and its namespace-scope `g(A)` move with the caller | `Ok([])` | compiles, same value |
| class moves, namespace-scope `g(A)` stays | `QualifierUnstable`; projected `legacy` | "use of undeclared identifier 'g'"; `::legacy::g(a)` compiles |
| a retained `legacy::g(long)` hid `::g(legacy::R<int>&)` from the written call | `QualifierUnstable` | "call to 'g' is ambiguous" |

The last case is why condition 2 exists: from `acme` the global `g` is no
longer hidden, the edited call gains a candidate, and the friend is no
longer the only best match.

## 4. The explicit instantiation at global scope

`template struct legacy::R<char>;` stays as written. Its evidence:

- the row `legacy` certifies as written: the name still denotes the
  retained part, which still has a first member;
- the row `R` (`SpecTarget`) certifies as written: qualified lookup in the
  retained part finds the template, and the declaration is in a namespace
  that encloses the template's ([temp.explicit]; declarative ownership);
- the members it instantiates are listed in the namespace of their
  patterns, write no text and need no evidence (rule E).

Clang 19 and 22 accept the edited program. The twins:

| case | answer | clang |
|---|---|---|
| written inside `legacy`, in a moved segment, template stays | `QualifierUnstable` on every row of `R` | "explicit instantiation of 'R' not in a namespace enclosing 'legacy'" |
| member definition `template<class T> int R<T>::h=0;` in a moved segment, template stays | `QualifierUnstable` | "cannot define or redeclare 'h' here because namespace 'acme' does not enclose namespace 'R'" |

Both are rule S2 with a placed declaration: the template and a declaration
of one of its specializations or members project to different namespaces,
so the entity has no single owner (`SplitRedeclaration`). The plan is wrong
and the refusal is per spelling. See 7.2 for naming the declaration.

## 5. Reuse and composition

| need | existing machinery | change |
|---|---|---|
| place a declaration | `OpeningSplit::decl_scope` | maps instantiations at every level; refuses the three unplaced conditions |
| refuse a lookup that meets an unplaced member | `direct`, `edges`, shadows, `projected_entity_owner`, `check_template_specs_owner` | none |
| prove no boundary cuts a declaration | `validate_no_straddle` | skips rule E members, records unplaced ones |
| name the failing opening | `SplitSegmentRefusal`, `map_view_error` | opening always set, file boundary |
| pin an opening | undescribed openings are `Retained` | none |
| compare candidates of a call | `adl_call` (WP-5135), `found_key`, `declaring_namespace` | one new function beside `check_qualified_candidates` |
| lookups of `T` and `T'` | `original_lookup`, `edited_lookup`, `NamespaceLookupAt::lookup` | none |
| namespaces associated after the edit | `AdlSet::namespaces_with_bringers` (WP-3885), `projected_owner` | none |
| default arguments | `default_args::check_default_argument_scope` | called for the kept form too |
| reopen a brace chain at a cut | the chain rule of WP-4710, `check_macro` at the cut | names from the declarations; header tokens are not read (9.2) |
| certify an edit written in a macro | the placement certificate: record, site, definition, fates, landings | the header rule in place of the landing's row query (9.3) |

K-1 (a written using-directive whose nominee the split renames whole) and
K-2 (one whose nominee the split divides keeps nominating the retained
part) decide which directive edges `P` has. This design decides which
declarations the build demands evidence for and how a call's candidates are
compared. Both read the one projection. They touch in three places:

1. **The session-build loop.** `build_split_session` rebuilds the session
   until no directive dangles. The unplaced list is computed once, before
   the first projection, from the plan alone, and is carried across the
   rebuilds unchanged; a dangling directive never changes placement.
2. **`edges`.** An unplaced using-directive refuses lookups through its
   scope (S3). A directive K-2 cannot read does the same. They are one
   rule: an edge the projection cannot prove refuses the lookups that would
   walk it, and nothing else. Neither is a session refusal.
3. **Candidate searches.** `X'` is an ordinary lookup of `P` and walks
   directive edges, so it sees K-1 and K-2 edges as `T'` has them. The
   searches of `A'` ignore using-directives by definition, so a divided
   nominee cannot add or remove an argument-dependent candidate.

Section 9 changes which plans build, not what a built plan means: a
namespace opened by a macro and divided by cuts is a divided nominee like
any other, and K-1 and K-2 read its segments as they read any.

The client guarantees of the directive design hold unchanged: every kept or
rewritten name is certified on its own row. `respelled_directives()` and
`unplaced_members()` are the two listings of what a session assumed beyond
the plan.

## 6. Plan

### 6.1 Steps

1. `validate_no_straddle`: skip rule E members (prototype).
2. `decl_scope`: map implicit instantiations to their templates at every
   level of the lexical walk (prototype).
3. One span function in `kiln_ast` for placement, used by `decl_scope` and
   by the driver scan; it reports the three unplaced conditions.
4. `validate_no_straddle`: record unplaced members instead of refusing;
   `RequalSession::unplaced_members()`; carry the list through the
   dangling-directive rebuilds.
5. `SplitSegmentRefusal`: `opening` always set; `boundary` a file location
   (the start of the outermost invocation for a token a macro delivers);
   close the unlisted arms of `map_view_error`.
6. `adl_call::check_unqualified_call` and its call in
   `check_namespace_spelling_impl` (prototype). Then replace the qualified
   lookup of `A'` by a search of one projected namespace bounded by the
   call (the membership walk `owns_at` uses, returning entries), and close
   the associated set under the inline namespace rule instead of refusing
   it.
7. Spec text (6.3), and the row of this package in the requalification
   design history.

Steps 1 and 2 are independent of the rest and unblock the example. Steps 3
to 5 and step 6 are independent of each other.

### 6.2 Test matrix

Every case runs at compat 19 and 22. "clang" means the edited source is
compiled by clang 19 and 22 and run, or its error is matched.

| case | expectation | clang |
|---|---|---|
| the example, cut before `m` | builds; `R` rows `legacy`; `g(r)` `Ok([])`; declarators and the explicit instantiation as written | edited program runs, same value; `::legacy::g(r)` rejected |
| static member of a nested class, with an explicit instantiation of the class | builds | edited program runs |
| member definition in a moved segment, class stays | `QualifierUnstable` as written and projected | error matched |
| explicit instantiation in a moved segment, template stays | `QualifierUnstable` | error matched |
| explicit specialization of a static member straddling a cut | refused `UnsupportedForm`, boundary and declaration named | none |
| a member owned by another module unit in a cut opening | builds; listed unplaced; lookups of its name `NoEvidence`; lookups of other names answered | none |
| the same, opening left out of the plan | builds; nothing unplaced | none |
| friend of a class template, owner query | `NotNamespaceMember` | none |
| the four argument-dependent twins of 3.3 | as in 3.3 | as in 3.3 |
| argument-dependent call that stays, class with its friend moves | `Ok([])` | edited program runs |
| argument-dependent call, associated namespace is inline | certified after step 6; `HiddenEntity` before | edited program runs |
| argument-dependent call with a callee from a macro | `HiddenEntity` | none |
| argument-dependent call in a session without a split | `Ok([])` when candidates are unchanged | edited program runs |
| the example in a namespace opened and closed by macros, cut before `m` (needs M-1 and M-2 of 9.5) | builds; same answers as the first row | edited program runs |
| macro-held opening left out, second opening moved | builds; rows answer | edited program runs |
| refusal from each plan validation | `opening` is set | none |

The first four rows, the twins of 3.3 and the two macro rows are in the
prototype. One existing test changes: the unqualified call of
`an_unqualified_or_macro_spelled_adl_call_keeps_the_refusal` (WP-5135) now
answers `Ok([])` as written, because nothing in its session is edited. The
rows for section 9 are in 9.6.

### 6.3 Spec text

`spec/ast.md`, "In-place wrap segments within a namespace split
(WP-4710)". Replace the sentence that begins "Any non-namespace declaration
or unsegmented nested opening whose `decl_extent.full` straddles a
boundary" with:

> Any non-namespace declaration or unsegmented nested opening whose
> `decl_extent.full` straddles a boundary is refused. An unsegmented nested
> opening that lacks an extent or cannot be ordered against the opening's
> boundaries is refused. A member of a class template specialization that
> an instantiation declared (the definition of a static data member
> instantiated from its out-of-class definition) writes no text and is not
> examined; a member of an implicit instantiation is placed where its
> template is written (WP-5162). Any other declaration that lacks an
> extent, cannot be ordered against the opening's boundaries, or belongs to
> another module unit is *unplaced*: the session is built,
> `RequalSession::unplaced_members` lists the declaration with its opening,
> and every lookup of the projection that would place it refuses. A query
> is refused `NoEvidence` when one of its lookups searches a part of the
> namespace for the name of an unplaced declaration, needs the owner of an
> entity that has an unplaced redeclaration or specialization, walks the
> using-directives of a namespace that holds an unplaced using-directive,
> or is written inside an unplaced declaration. Every other query is
> answered.

Replace "Every refusal from `RequalSession::with_split_segments` returns a
`SplitSegmentRefusal` naming the offending segment index, opening `DeclId`,
boundary `Loc`, and declaration `DeclId` where applicable" with:

> Every refusal from `RequalSession::with_split_segments` returns a
> `SplitSegmentRefusal` that names the opening whose edit cannot be
> written, and the segment index, boundary and declaration where
> applicable. A boundary is a location in a file; a token held by a macro
> is named by the start of its expansion. An opening the plan does not
> describe is wholly `Retained`, so a client that removes the segments of
> the named opening's root opening and builds again obtains a session in
> which that opening stays.

"Qualifying a call that used argument-dependent lookup (WP-5135)". In the
list of refusals, remove "a spelling left unqualified," from the
`HiddenEntity` entry, and add after the list:

> **Keeping a call that used argument-dependent lookup (WP-5162).** The
> spelling left unqualified is certified by its candidates. `X` and `X'`
> are the ordinary unqualified lookup sets at the call in the unit and in
> the edited program. The namespaces associated after the edit are the
> projected owners of the recorded bringers, each at its outermost
> enclosing class, with the inline namespace set; `A'` is what their
> searches find at the call without using-directives. The friends of the
> associated classes are unchanged. The query answers `Ok` with an empty
> path when `X'` holds only functions and function templates, every entry
> of `X'` and `A'` is in `X` or is declared, before the call, by a
> namespace of the written associated set, and the selected function is a
> friend of an associated class or is found again by `X'` or by the search
> of the namespace that owns it after the edit. The selected function is
> then the best viable function of a subset of the written candidates that
> contains it. A failed condition answers `QualifierUnstable`. The
> default-argument rule below applies to `X'` and `A'`. A callee from a
> macro, an operator-function-id, a unit that uses modules, incomplete
> routes, a set recorded without bringers and a lookup in more than one
> scope keep `HiddenEntity`. A hidden friend keeps `NotNamespaceMember` for
> its owner and for every qualified spelling.

"Projected semantic namespace ownership (WP-4735)": add that the owner of a
function declared only by a friend declaration is `NotNamespaceMember`
whether or not its class is an instantiation.

## 7. Limits and findings

### 7.1 Limits of this design

- An operator expression or literal suffix has no as-written query, so a
  client cannot learn that `a + b` stops finding a retained namespace-scope
  `operator+` once the operand's class moves. The candidate rule of section
  3 covers it once member and built-in candidates are added to both sides.
- The certificate of a call covers its own lookup and overload resolution.
  What the instantiation of a selected template looks up through dependent
  names is outside it, as for every other row.
- Before step 6 completes, an associated namespace that is inline or has no
  name keeps `HiddenEntity`.

### 7.2 Findings outside this design

1. `SplitRedeclaration` reaches the client as `QualifierUnstable` on every
   row of the entity and does not say which declaration is on the other
   side. One explicit instantiation or member definition in the wrong
   segment refuses every spelling of its template. A listing like
   `unplaced_members()` for split redeclarations would let a client report
   the declaration to move.
2. In a split session, a declarator whose owner would be the new namespace
   is always unowned (`declarative_ownership_at`). With the general queries
   an out-of-class member definition, explicit specialization or explicit
   instantiation of a template that moves answers `QualifierUnstable` as
   written and for every respelling, although clang accepts the edited
   program (`template struct ::acme::R<char>;`, a member definition that
   moves with its class). Whether the dedicated declarator queries cover
   every such row was not established.
3. A use of a local variable or parameter (`r` in `g(r)`) answers
   `NoEvidence` as written and `NotNamespaceMember` for its owner. The two
   should agree; a client that requires an as-written certificate for every
   kept name refuses on locals.
4. The straddle scan and `decl_scope` use different span functions (all
   extent rows against one). Step 3 removes the difference.

## 8. Open questions

1. Should `with_split_segments` report one refusal per root opening in one
   call, so that a client pins all unwritable openings in one retry? The
   retry is validation only, so this design does not add it.
2. Should a session be able to build with a whole opening unplaced (2.5,
   the rejected alternative), for a client that wants answers about the
   rest of the unit before it decides the plan?
3. When the rule of section 3 does not apply, should the row answer
   `NoEvidence` for incomplete routes instead of `HiddenEntity`? The design
   keeps the reason clients already see.
4. Should the kept form of a call be certified when its lookup runs in more
   than one scope, by running the comparison per scope?

## 9. Namespaces opened by a macro (WP-5176)

```cpp
#define OPEN namespace legacy {
#define CLOSE }
OPEN
int keep;
int move_me;
CLOSE
```

`keep` stays and `move_me` moves. The same source with the header and the
closing brace in file text is certified today.

### 9.1 What refused, and why

| plan | answer | where |
|---|---|---|
| `Retained`, `Moved`, `Retained` with both cuts in file text | `InsideMacroInvocation` at the opening brace | `validate_opening_tiling`: an opening with more than one segment needs both braces in file text |
| the same, once the tiling is bounded by the invocations | `InsideMacroInvocation` | `validate_reopen_chain`: every header token of every opening of the chain must be file text |
| one whole `Moved` segment (`with_retained_openings`) | `InsideMacroInvocation` at the name | `validate_renamed_root_header`: the name is read as file text |

No proof is missing in any of the three. `placement_admissible` certifies
both boundaries of `move_me` (K-7), and the preprocessing record holds every
fate of the token `legacy` (KM-1): one `Delivered`, at the name of the
opening. Two decisions were missing: what the close and reopen are written
from when the header is not file text, and where the rename of a delivered
name is written.

### 9.2 The cut (rule M)

**The edit.** At a cut the client writes, in file text, one `}` for each
brace group of the root-to-run chain, and then, outermost first, one
`namespace <names> {` for each brace group. The names of a group are the
names of the declarations of the openings that share its brace
(`NamespaceDef::component_index` and `component_count`), joined by `::`,
with the root replaced by the root name of the side that starts at the cut.
Nothing is copied from a header and no macro is expanded again.

| header, delivered by `OPEN` | written at a cut where a `Moved` segment starts |
|---|---|
| `namespace legacy {` | `} namespace acme {` |
| `namespace legacy::sub {` | `} namespace acme::sub {` |
| `namespace legacy { namespace d {` | `} } namespace acme { namespace d {` |

This is the rule of WP-4710 for the brace chain with its source of names
stated: the declarations, never the header text.

**Why the macro's closing brace still pairs.** A cut closes as many brace
groups as it reopens, and reopens them in the same order. The stack of open
brace groups after the inserted text therefore has the depth and the shape
it had before it: position `i` holds a reopened instance of the group that
held position `i`. Every token of `T` after the cut meets the stack it met
in `T`. So each `}` of `T`, written in the file or delivered by `CLOSE`,
closes the reopened instance of the group it closed in `T`, and the last
segment of each opening ends at the brace that ended the opening. Only the
count is used; no token of a macro is read. A reopen with a different
number of groups than the header breaks the count (`namespace acme {
namespace sub {` for `namespace legacy::sub {`; clang: "expected '}'"),
which is why the edit mirrors the groups.

The argument needs the inserted text to be lexed as exactly these tokens
and to disturb no other token. Both are checked at the cut and neither
looks at the header: the cut is a file location that `placement_admissible`
admits (a member boundary outside every invocation, argument and directive;
K-7 admits the boundary just before an invocation that starts a member and
just after one that ends one), and `namespace` and each name to be written
are not macros there (`check_macro`).

**Rule M.** A plan that cuts opening `O` is admitted when

- M1. each cut passes `validate_cut_boundary` as today;
- M2. each cut lies in the body of `O` in file text, in increasing order
  and in one file entry. The body starts at the end of the opening brace,
  or of the outermost invocation that delivers it, and ends at the start of
  the closing brace, or of the outermost invocation that delivers it. When
  one invocation delivers both braces the body has no file text and the
  plan is refused `InsideMacroInvocation` at that invocation;
- M3. no opening of the chain is inline or carries an attribute
  (`UnsupportedForm`, unchanged). Whether a header token is delivered by a
  macro is not examined, and neither is `NamespaceDef::not_spelled`;
- M4. the first segment is `Retained`, or the header is renamed (9.3). The
  last segment is on either side.

A member that a macro delivers is placed by the file range of its outermost
invocation, as today. With `#define OPEN namespace legacy { int first;` the
variable `first` is in the first segment; a member delivered by the closing
macro is in the last.

**Inline and attributed headers.** They refuse a cut whether they are
written in the file or in a macro, and for the same reason: the reopened
header has to carry something. Reopened as `} } namespace acme { namespace
v1 {`, a part moved out of `namespace legacy { inline namespace v1 {` is no
longer a member of `acme` (clang: "no member named 'move_me' in namespace
'acme'"); the first opening of `acme::v1` in `T'` must be written `inline`,
and an attribute must be repeated or not, attribute by attribute. That is a
rule about reopening a kind of namespace, not about macros, and it is not
decided here. Such an opening is moved whole (9.3; a whole opening keeps
its header) or stays whole.

**`not_spelled`.** A cut refused `UnsupportedForm` when a header of the
chain had something between two of its tokens that is not whitespace or a
comment (a macro that expands to nothing, `_Pragma`, a directive). The
header is neither read nor copied nor changed by a cut, and the tokens of
`T'` are those of `T` plus the inserted text, so the flag has no bearing.
`namespace legacy EMPTY {` in file text can now be cut as well.

### 9.3 The rename (rule H)

When the first segment of a root opening is `Moved`, its header names
`acme` in `T'`. The name of the opening is one token. In file text it is
replaced where it stands. Delivered by a macro, it is replaced once at its
*site*, the place where the token is written:

| site | edit |
|---|---|
| a replacement list: `#define OPEN namespace legacy {` | `#define OPEN namespace acme {` |
| a replacement list: `#define NAME legacy`, used as `namespace NAME {` | `#define NAME acme` |
| an argument: `BEGIN(legacy)` with `#define BEGIN(n) namespace n {` | `BEGIN(acme)` |

Every copy of the site's token changes with it, so the certificate is about
all of them.

**Rule H.** The rename at site `W` is certified when

- H1. the preprocessing record is complete; `W` is one identifier token
  that spells the old root, without a line splice or comment inside, in the
  unique live instance of a file that is not precompiled; in a replacement
  list, the new root is not a parameter of the macro
  (`Landing(QualifierIsParameter)`) and no other definition has to stay
  identical to this one (`Landing(MacroRedefined)`);
- H2. every fate of `W` in the unit is `Delivered`. `Stringized`, `Pasted`,
  `Dropped`, `Invoked`, `Directive` and `Unrecorded` refuse under their
  `LandingReason`;
- H3. every delivered copy is the name of a root opening whose first
  segment is `Moved` in this plan. What a copy names is read from the
  declaration at the delivered location (K-6). A copy that names an opening
  that keeps its header, or that is anything else, refuses
  `Landing(LandingDiffers)`;
- H4. the new root is not a macro where a copy is rescanned
  (`QualifierIsMacro`).

H1, H2 and H4 are the functions of the placement certificate for a
qualifier written in a macro (`check_record`, `check_site`,
`check_definition`, the fates, `check_landing`). H3 stands where that
certificate runs the row query of each landing: the question asked of each
copy is "is this a header the plan renames" and the plan answers it.

A refusal is a `SplitSegmentRefusal` for the opening whose first segment
asked for the rename. Its `boundary` is the file location of the invocation
whose copy is refused, or of the opening's own invocation when H1 fails.
`decl` is the opening that keeps its header when H3 fails on one.

| source | plan | answer |
|---|---|---|
| `OPEN int a; CLOSE` | whole `Moved` | certified |
| `OPEN int move_me; int keep; CLOSE` | `Moved`, `Retained` | certified: rename and one cut |
| two openings from `OPEN` | both whole `Moved` | certified, one edit |
| two openings from `OPEN` | first `Moved`, second stays | `Landing(LandingDiffers)` at the second `OPEN` |
| `namespace NAME {`, `STR(NAME)` elsewhere | whole `Moved` | `Landing(Stringized)` |
| `namespace NAME {`, `NAME::a` elsewhere | whole `Moved` | `Landing(LandingDiffers)` at the use |
| `BEGIN(legacy)` | whole `Moved` | certified |
| `BEGIN(legacy)`, the macro also writes `#n` | whole `Moved` | `Landing(Stringized)` |
| `#define OPEN namespace legacy::sub {` | whole `Moved` | certified: `namespace acme::sub {` |
| `#define IN(...) namespace legacy { __VA_ARGS__ }` | whole `Moved` | certified |
| `acme` is a macro at the expansion | whole `Moved` | `QualifierIsMacro(acme)` |

**A copy that is a qualifier.** With `#define NAME legacy`, `namespace NAME
{ int a; }` and `NAME::a`, renaming the site is right when `a` moves, but
the copy in `NAME::a` is an edit of a written row, and a row is certified
by a query of the built session. The session is not built while its plan is
validated. This design refuses; the plan below moves the opening without
the rename.

**Moving without the rename.** Rule M needs no rename when the first
segment is `Retained`, and the first segment may be empty: one cut directly
after the invocation that opens the namespace.

```cpp
OPEN
} namespace acme {
int a;
CLOSE
```

The header stays, `legacy` keeps an empty opening, and the projection
models exactly that program. Every refusal of rule H leaves the client this
plan. It is also the plan for a macro the client may not edit.

### 9.4 Copies the session does not see

**In other files of the unit.** They are seen. The fates of a token cover
every expansion the unit preprocesses, in every file, so H2 to H4 hold for
copies in files the client does not edit. Such a copy still has to be the
name of an opening the plan renames.

**In other units.** A session certifies its unit, and a site in a header is
edited for every unit that reads the header. Two additions make the
agreement checkable:

- `RequalSession::renamed_headers() -> &[RenamedHeader]`, with
  `RenamedHeader { opening: DeclId, site: Loc }`: for each root opening
  whose header the session renames, the file location of the token to
  replace. It is the name itself for a header in file text and the site
  otherwise. Openings that share a site are edited once.
- `RequalSession::header_site(site: Loc) -> Result<usize, RequalReason>`:
  rule H for a site, in any split session, including one whose plan renames
  nothing. `Ok(n)` says that the unit delivers `n` copies and each is the
  name of a renamed header. `Ok(0)` says that the unit reads the token and
  delivers it nowhere. A site that is not in a replacement list or an
  argument answers `UnsupportedForm`.

The client writes the edit at a site when every unit that reads the site's
file answers `Ok`. A unit that never reads the file has no location for the
site and no say.

**In units and configurations no session is built for.** A consumer outside
the build, the skipped group of a conditional, a definition no unit
expands: nothing is certified there. This is the limit of every edit to
shared text, not one of macros. Which files the client may edit is its
rule; the session knows only that the site's file instance is live, unique
and not precompiled.

### 9.5 Steps

Numbered apart from 6.1; nothing here depends on sections 2 to 4 except the
shape of a refusal (decision 4).

- M-1. `validate_opening_tiling`: bound the body by the invocations that
  deliver the braces (M2), from the end of the last token of the opening
  invocation to the start of the closing one; check the order of body
  start, cuts and body end explicitly; refuse one invocation that delivers
  both braces (prototype).
- M-2. `validate_reopen_chain`: examine the declarations only (M3); keep
  `check_macro` for the words written at the cut (prototype).
- M-3. `landing::certify_header_site`, called by
  `validate_renamed_root_header` when the name is not file text, with the
  set of names the plan renames (prototype). Compare the bytes of the site
  with the old root; the prototype relies on the delivered name. Take the
  file location of a refused fate from the fate; the prototype names the
  opening's invocation for `Stringized` and the other fates of H2.
- M-4. `RequalSession::renamed_headers()` and `header_site()`. Both read
  what M-3 computes; `header_site` allows no copy.
- M-5. Spec text (9.7) and the matrix (9.6).

M-1 and M-2 are the cut and certify the example of this section. M-3 and
M-4 are the rename and do not change what M-1 and M-2 admit.

### 9.6 Test matrix

Every case runs at compat 19 and 22; "clang" as in 6.2.

| case | expectation | clang |
|---|---|---|
| `OPEN`/`CLOSE`, `Retained`, `Moved`, `Retained` | builds; `keep` as written; `move_me` projected `acme` | edited program runs |
| `#define OPEN namespace legacy::sub {`, the same plan | builds; moved row projected `acme::sub` | runs with `} namespace acme::sub {`; "expected '}'" with two groups |
| `#define OPEN namespace legacy { namespace d {`, `#define CLOSE } }` | builds | edited program runs |
| the macros deliver members beside the braces | builds; the members are placed by their invocations | edited program runs |
| name from a macro, braces in the file; keyword from a macro | builds | edited program runs |
| inline namespace in the chain, in a macro and in the file | `UnsupportedForm` both | error matched for the reopen without `inline` |
| attribute in the header, in a macro and in the file | `UnsupportedForm` both | none |
| one invocation delivers both braces, cut between its arguments | `InsideMacroInvocation`; opening and file location | none |
| a cut before the end of the opening invocation | refused | none |
| header with an empty macro between its tokens, in the file | builds | edited program runs |
| every row of the table in 9.3 | as listed; refusals name the opening and a file location | certified rows run; `acme` as a macro: error matched |
| two openings from one macro, one stays: empty first segment instead of the rename | builds | edited program runs |
| `with_retained_openings` over a macro-opened root | as whole `Moved` | edited program runs |
| `header_site` in a second unit: no expansion; an opening that stays; a stringized copy | `Ok(0)`; `Landing(LandingDiffers)`; `Landing(Stringized)` | none |
| `renamed_headers`: header in the file; two openings sharing a site | the name; one site twice | none |

All rows but the last two are in the prototype.

### 9.7 Spec text

`spec/ast.md`, "In-place wrap segments within a namespace split
(WP-4710)". After the paragraph that defines a close and reopen at a
boundary, add:

> The reopened headers are written from the declarations: one `namespace`
> header per brace group of the chain, naming the declarations of the
> openings that share the brace, the root replaced by the root name of the
> side that starts at the boundary. No header text is copied and no macro
> is expanded again, so a header or a brace delivered by a macro does not
> refuse a boundary (WP-5176). The body of an opening is bounded by its
> braces, or by the outermost invocations that deliver them; every boundary
> lies between them, and an opening whose braces one invocation delivers
> has no boundary (`InsideMacroInvocation`).

In the list of refusals of a boundary, keep "relies on a macro-expanded
close/reopen token" and the inline and attribute entries; they concern the
text written at the boundary and the declarations of the chain.

After the sentence on whole-opening renames, add:

> A root opening whose first segment is `Moved` has its name replaced. A
> name delivered by a macro is replaced once at its written site, a token
> of a replacement list or of an argument. The session certifies the site
> as a placement certificate does (the record, the site, the definition and
> each landing; "Namespace qualifier edits at a written site"), with one
> rule in place of the landing's row query: every fate of the token is
> `Delivered` and every delivered copy is the name of a root opening whose
> first segment is `Moved`. Any other copy refuses
> `Landing(LandingDiffers)`. `RequalSession::renamed_headers` lists, for
> each renamed opening, the file location to edit.
> `RequalSession::header_site` answers the same rule for a site in any
> split session and allows a site with no copy; an edit to text that
> several units read is certified by each unit that reads it. The first
> segment may be empty and `Retained`: the opening then keeps its header
> and needs no rename.

`spec/pp.md` needs no change: the fates, `written_range` and
`delivered_before` are used as specified.

### 9.8 Limits and open questions

- A site whose token is also delivered as a qualifier (9.3) refuses. It
  needs the header rule and the row query to certify one site together.
- A cut in a chain with an inline or attributed opening refuses, in a macro
  as in the file. Macros that open a versioned inline namespace are the
  common case of this.
- An opening whose braces stand in other files than its members (a pair of
  included prefix and suffix files) refuses a cut as it does today: the
  body is not in one file entry.
- An attribute that a macro supplies only in another configuration is not
  seen, like everything in a configuration the unit does not preprocess.
  Open question: keep `UnsupportedForm` for a header with something between
  its tokens, in the file and inside a macro, to stay conservative about
  that? The evidence would be a new header flag computed by the parser's
  header scan from the file ranges of the invocations; the design leaves it
  out because the certificate is the unit's in every other respect.
- Open question: should `header_site` answer for a name in file text as
  well, so that a client checks every header edit of a shared file through
  one query?
