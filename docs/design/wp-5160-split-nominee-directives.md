# WP-5160: a using-directive whose nominee the split divides

Extends the directive contract of WP-5136 ("K-1": a written `using namespace` directive whose nominee the split renames
whole) to a nominee that keeps a part on the `Retained` side. Basis: spec/ast.md, the split projection (retained
openings WP-4697, wrap segments WP-4710, projected ownership WP-4735), `docs/design/ns-view-requal.md`. Clause names
are the working draft's. Nothing lands from this note. The diff next to it
(`wp-5160-split-nominee-directives.prototype.diff`) is a working prototype of §5 steps 1 to 5 with the tests of §5.2; it
is evidence for the answers quoted below, not the implementation.

Terms. `legacy` is the old root, `acme` the new root. A namespace of the old root's tree is *divided* when some of its
openings or segments stay (its *retained part*, still `legacy::…::N`, `NsRef::Real`) and some move (its *moved part*,
`acme::…::N`, `NsRef::New`). T is the unit as written, T′ the unit after the client's edit, P the session's
projection. "The client" is downstream refactoring tooling that builds a session and asks row queries.

## 0. Decisions

1. **No new session input.** The directives the client inserts are already a session input (`AddedUsingDirective`).
   The session needs nothing else: no declared pairing, no respelling plan. The client passes the inserted directives
   and asks the existing row queries.
2. **K-2, one more arm of the K-1 rule.** A written using-directive whose text no longer nominates a part of its
   nominee, and whose nominee keeps a retained part that its rooted path nominates at the directive, keeps nominating
   **the retained part**. The client respells it. The projection answers every other query as if it had (§2.2).
3. **The moved part is nominated only by a directive the client adds.** Nothing is implied: without that directive the
   names of the moved part are not visible through the written one, and their rows refuse as written (§2.4, §3).
4. **The directive's own row.** `respell_admissible_projected` on the row answers with the namespace that encloses the
   part the session reads the directive as nominating: `::legacy::sys` for the headline case. The whole-nomination
   form of K-1 answers too. The row certifies only spellings that nominate that part (§2.3).
5. **The session says which directives it read by a respelling**: `RequalSession::respelled_directives()`. Each listed
   directive must be respelled with a spelling certified on its row, or the plan is not certified (§2.4).
6. **Soundness is per row**, as before: a certified row finds in T′ what it found in T. Pairing the written
   directive with an added one for the moved part is not what makes a named row sound, and it is not always enough
   (§3.3, case S4). It is what keeps uses that have no spelling query (operators, literal suffixes) when the directive
   is written outside the old root's tree (§3.4).
7. **Reuse.** The rule lives in the function that holds K-1, uses the same "respelled" mark, the same session-build
   check and the same row check. No second projection, no second path through the driver (§4).
8. **The secondary question** (wholesale `NoEvidence` in a segment session with three directives) is this gap, not a
   separate fix (§6).
9. **Unchanged:** namespace aliases resolve by their text; a directive written in a macro expansion is never read by a
   respelling; the in-place declarator queries; block-scope directives (§7).
10. **Three defects next to this work** were found and are not part of it. Each needs its own fix (§7.1).

## 1. The gap

```cpp
// dep/keep.h (stays)      namespace legacy { int dep_anchor(); namespace sys { int stays_sys(); } }
// own.h (moves)           namespace legacy { int owned_fn(); namespace sys { int moving_sys(); } }
// a.cpp
#include "own.h"
using namespace legacy;                                    // D1
using namespace sys;                                       // D2: nominee legacy::sys, divided
namespace legacy { int owned_fn(){return 1;} namespace sys { int moving_sys(){return 2;} } }   // moves
int user(){ return owned_fn()+dep_anchor()+stays_sys()+moving_sys(); }
```

The client's edit: `using namespace legacy; using namespace ::acme; using namespace ::legacy::sys; using namespace
::acme::sys;`. Once `::acme` is nominated before D2, the written `sys` finds `legacy::sys` and `acme::sys` and is
ambiguous ([namespace.udir], [basic.lookup.unqual]). Both compilers reject T′ with the written `sys` kept.

Answers today, retained-openings session, added directives `::acme` at D2 and `::acme::sys` after D2:

| row | as written | `respell_admissible_projected`, unrooted | rooted |
|---|---|---|---|
| D2 `sys` | `QualifierUnstable` | `QualifierUnstable` | `QualifierUnstable` |
| `owned_fn`, `dep_anchor`, `stays_sys`, `moving_sys` in `user` | `NoEvidence` | `NoEvidence` | certified |

Two causes:

- **G1, the projection.** `resolve_written_target` resolves D2 by its text, finds two parts, and refuses. K-1 does not
  apply because the nominee is not renamed whole. An unreadable directive at file scope refuses every unqualified
  lookup that reaches the global namespace. That is the `NoEvidence` on the four names, although each of them is found
  by exactly one of the directives of T′.
- **G2, the row query.** `respell_admissible_projected` takes its target from `projected_ref_owner`, which refuses a
  divided namespace by design (`QualifierUnstable`: the entity "namespace `sys`" has two owners). On a directive row
  the question is narrower: which namespace encloses the part this directive nominates.

`respell_admissible(row, 0, Real(legacy), rooted = true)` already certifies `::legacy::sys` on D2 today. Only the two
gaps above keep the session from using that fact.

## 2. Contract

### 2.1 Input

Unchanged. `RequalSession::with_retained_openings` and `with_split_segments` take the moved openings or segments, the
new root and `added: &[AddedUsingDirective]`. Every directive the client inserts is in `added`, with its site, written
path, rootedness and target path. For the headline case:

```text
added = [ { at: start of D2,                    written: [acme],      rooted, target: [acme] },
          { at: start of the member after D2,   written: [acme, sys], rooted, target: [acme, sys] } ]
```

The second site may equal the first: coincident additions take effect in input order, each before the token at its
site. The existing site and nomination checks apply (`DirectiveSite`, `DirectiveNomination`): in particular the moved
part must be open before the site.

Alternatives rejected. (a) A declared respelling plan for written directives as a new input: the session can derive
the only reading that is ever certifiable (§2.2), so the input would duplicate it and add a way to disagree with it.
(b) Pairing as a session-level requirement ("the retained respelling is certified only if a directive for the moved
part is added at the same position"): it is neither necessary for the rows that have a query nor sufficient (S4), and
it would refuse sound plans in which no name of the moved part is used after the directive.

### 2.2 How the session reads a written directive

For a written using-directive D with original nominee N, in a split session, in this order:

1. **By its text.** D's written nomination is looked up in P at D's position, after every written and added directive
   before it. If it nominates exactly one projected namespace and that is a part of N (retained or moved), D nominates
   that part.
2. **Renamed whole (K-1).** Else, if the split moves every opening and segment of N, D nominates the renamed
   namespace.
3. **Retained part (K-2, new).** Else, if N keeps a retained part, D nominates the retained part.
4. **Else** D is unreadable: a lookup through it refuses, as today.

Arms 2 and 3 exclude each other. Both have the same three guards, and D falls to arm 4 when one fails:

- D is not written in a macro expansion and is not a namespace alias;
- the rooted canonical path of the part, looked up at D's position in P, nominates that part (so the part is declared
  before D and no component is shadowed);
- D is not *dangling*: when the session is built, some whole-nomination respelling of D, rooted or not, certifies on
  D's row (`respell_admissible`). The check repeats until no directive is newly marked, as in K-1.

A directive read by arm 2 or 3 is *read by a respelling*. Its text in T′ is the client's to write.

Why the retained part and not a choice. When the text is ambiguous or lost, T′ needs one directive per part that later
code uses. The written directive can become one of them and the other must be inserted. Fixing which is which costs
nothing (the client can always add the other one) and removes an input. The retained part is the one whose path does
not change, so the respelling is the least edit and stays valid if the moved part is later moved again.

Arm 1 is unchanged and is deliberately first: a directive whose text still decides is not the client's to reinterpret.
Two consequences, both already true today:

- Without an added directive for the new root before it, the written `sys` still finds only `legacy::sys`. D2 is read
  by its text, stays as written, and is not listed.
- A directive written where only the moved part is visible (inside a moved opening, or before the retained part opens)
  nominates the moved part by its text. The names of the retained part then need a directive the client adds
  (`::legacy::sys`), symmetrically.

### 2.3 Row queries

On the `UsingDirective` row of a written directive in a split session:

- `respell_admissible_projected(session, row, replaced, rooted)` with `replaced` up to the number of named qualifier
  components takes as target **the namespace that encloses the part D nominates in P**
  (`NamespaceLookupAt::split_directive_owner`), not `projected_ref_owner(row)`. With `replaced` equal to the number of
  components it answers the full qualifier to write: `[legacy]` for D2, written `::legacy::sys` when rooted. A nominee
  below an inline namespace gets the inline namespace in the answer (`[legacy, v1]`).
- One more than that number is the whole-nomination form of K-1: the target is the part itself and the answer is its
  path (`[legacy, sys]`). It is offered where K-1 offers it: for a directive read by a respelling, or read by its text
  as a moved part.
- `respell_admissible(session, row, replaced, target, rooted)` certifies a spelling only if it nominates, at D's
  position in P, **the part the session reads D as nominating**. A spelling that nominates the other part, another
  namespace, or none refuses with `QualifierUnstable`. So does the spelling as written of a directive read by a
  respelling. Macro state of new components (`QualifierIsMacro`) and the token boundary of an added or removed `::`
  are checked as in K-1.

Other rows are answered in P as before. `projected_ref_owner` keeps refusing a divided namespace.

`RequalSession::respelled_directives() -> Vec<WrittenRefId>` lists the `UsingDirective` rows of the directives read by
a respelling (arms 2 and 3), in table order. Empty outside split sessions.

### 2.4 What the client guarantees

The session's answers describe T′ only if T′ is the edit the session was told about:

1. Every inserted directive is in `added`, and nothing else is inserted that lookup can see.
2. Every row in `respelled_directives()` is rewritten with a spelling certified on that row. If the client cannot
   rewrite one (it is in a file it may not edit), the plan is not certified: it must change what it adds.
3. Every other written directive keeps its text, or gets a spelling certified on its row.
4. Every name the client keeps or rewrites is certified on its own row in the form it will have.
5. As today, the session is per translation unit: a header's directives are checked in each unit that includes it.

Guarantee 4 is where the moved part is covered. The client does not have to prove that it nominated the moved part:
if it did not, each name of the moved part that later code finds through D refuses as written
(`QualifierUnstable`), and the client either adds the directive or qualifies the name.

For the headline case the calls are: build the session with the two additions; `respelled_directives()` returns D2's
row; `respell_admissible_projected(D2, 0, true)` returns `[legacy]`; the four names in `user` certify as written.

## 3. Soundness

### 3.1 The claim

> If the client keeps guarantees 1 to 3, then for every row whose spelling (as written or respelled) the session
> certifies, lookup of that spelling at that row in T′ finds the entities the row found in T, in their projected
> namespaces.

### 3.2 Argument

**L1. P's directive edges are T′'s.** By induction on source order. A directive's nomination is resolved at its own
position from the namespaces and directives before it (an added directive at D's site is before D). A cycle through D
itself refuses. For a directive read by its text, T′ has that text and P resolved it with the rules of
[namespace.udir] and [basic.lookup.unqual] in the edited structure, so both agree. For a directive read by a
respelling, T′ has a spelling certified on its row (guarantee 2), and the row check certifies only spellings that
nominate, in P at D, the part P gave D (§2.3). If no spelling can certify, the session marked D dangling when it was
built and D is unreadable instead. Added directives are checked against their declared target when the session is
built.

**L2. `::legacy::sys` names the retained part.** The rooted path starts in the global namespace and each component is
declared in the previous one, so qualified lookup finds it there and does not consult using-directives
([namespace.qual]). The session resolves the path it proposes with the same rules and requires the result to be the
retained part, so the cases where that reasoning fails are refused, not assumed away: a component that is a macro at D
(`QualifierIsMacro`, S19), a retained part that opens only after D (S17), an unrooted path that binds a nearer namespace
(S21). For a nominee below an inline namespace the canonical path names the inline namespace (S7).

**L3. Named rows.** With L1, P is the namespace and directive structure of T′. The existing row check looks the
spelling up in P with the nearest-common-ancestor rule and transitive closure of [namespace.udir] and compares what it
finds with what the row found in T. K-2 changes no part of that check. It changes only which edges P has, and L1 says
those are right.

So K-2 adds no new trust: it replaces "this directive is unreadable" by an edge that T′ really has.

### 3.3 Why pairing is not the criterion

The tempting argument is directive-level: "D′ (retained part) plus an added directive A for the moved part, at the
same position, is equivalent to D". It holds in one situation and fails in another.

**Lemma P (pairing, outside the tree).** Let D be written in namespace scope S, outside the trees of both roots, and
let both roots be members of the same namespace. Let A nominate the moved part and sit at D's position in S. Then
after both, a name of N's two parts appears in the same namespace as it did through D: the nearest enclosing namespace
of S and `legacy::…::N` is also that of S and `acme::…::N`. The union of the two parts' members is N's members. The
directives written inside N are in one part or the other, so the transitive closure reaches the same directives; the
lemma applies to each of them only if its own nominee is not divided. An unnamed namespace in the moved part carries
its own implicit directive there (S8).

The lemma leaves two things to the row check even outside the tree: a class or enumeration name and a non-type of the
same name that land in different parts are no longer in one namespace, so the non-type no longer hides the type
([namespace.udir], a name found in two namespaces; S11); and a position between D and A when they are not adjacent.

**Inside the tree the lemma is false.** If D is written inside the old root's tree, the names of N appeared in a
namespace inside `legacy`. Through A they appear in the namespace that encloses both `legacy` and `acme`. A name that
used to hide an outer declaration can now compete with it. S4 is such a case and both compilers accept T′ with a
different callee. The row check refuses it (`QualifierUnstable`), paired or not. The same shift exists for K-1 today
when a directive that stays in `legacy` nominates a namespace renamed whole.

This is why §2 certifies rows and does not certify directive plans.

### 3.4 Effects, one by one

| effect | answer |
|---|---|
| `::legacy::sys` names the same namespace | L2; S1, S7, S17, S19, S21 |
| ambiguity of the nominee introduced by an added directive | arm 3 and the respelling; the written text refuses on its row; S1, S7, S14 |
| ambiguity of a name introduced by an added directive | L3: the row's found set differs and it refuses; S10. Class against non-type across parts: see §7.1(a); S11 |
| nested directives, directives inside the tree | L1 per directive, L3 per name; S4 |
| transitive nomination | P closes over edges with the initiating scope kept ([namespace.udir]/2-4); S6 |
| inline namespaces | P's nominated set includes the inline set; the answer names the inline namespace; S7 |
| unnamed namespaces | each part has its own, with its implicit directive; S8 |
| directives in other scopes and headers | every written directive in the unit is read by §2.2, wherever it is written; guarantee 2 covers one the client cannot rewrite; guarantee 5 covers other units |
| names in later code of the unit | each is a row and has its own check (guarantee 4); later qualified names through the divided namespace refuse as written; S10, S14 |
| block-scope directives | the directive's row is respelled the same way; names looked up through a block-scope directive in a split session refuse `NoEvidence` as written, as today, and certify rooted; S5 |
| argument-dependent lookup | not affected by using-directives ([basic.lookup.argdep]); the associated namespace of a moved entity is its moved part with or without any directive; S12 |
| operators and literal suffixes found through the directive | rows of role `Operator` and `UdSuffix` answer `NoNameToken` to the spelling query, today and after this change. Lemma P keeps them when D is outside the tree and paired. Inside the tree nothing certifies them: §7.1(c); S22 |

### 3.5 Cases

Each case was compiled as T′ with clang 19 and clang 22 (`-std=c++20 -fsyntax-only`, with `static_assert`s on the
values), certified form and refused twin; the two agree on every line. The session column is the prototype at compat 19
and 22 (identical). "S13" is a directive written in a moved scope.

| case | shape | T′ in clang 19 and 22 | session |
|---|---|---|---|
| S1 | headline | `::legacy::sys` + `::acme::sys`: accepted. Unrooted `legacy::sys`: accepted. Written `sys` kept: "reference to 'sys' is ambiguous". No directive for the moved part: "use of undeclared identifier 'moving_sys'" | D2 as written `QualifierUnstable`, qualifier `[legacy]` rooted and unrooted, whole `[legacy, sys]`; four names certified as written. Without `::acme::sys`: `moving_sys` `QualifierUnstable` as written. With nothing added: D2 certified as written, `owned_fn` and `moving_sys` `QualifierUnstable` |
| S4 | D inside `legacy::other`, a global `v(long)`, moved `sys::v(double)` | as written with the moved part added: accepted, **calls `::v(long)` instead** (value 13, was 23). `::acme::sys::v`: accepted, 23 | `v(0L)` as written `QualifierUnstable` with or without the added directive; rooted `[acme, sys]` |
| S5 | D at block scope | written `sys`: ambiguous. Rooted directive, call qualified: accepted. Call as written: undeclared | D row: as written `QualifierUnstable`, whole `[legacy, sys]`. Names through it: `NoEvidence` as written, rooted certified |
| S6 | `namespace hub { using namespace legacy::sys; }`, `using namespace hub;` | `::acme::sys` added in `hub`: accepted. Not added: undeclared `mv` | D certified as written; `mv()` certified as written only with the addition, else `QualifierUnstable` |
| S7 | `legacy::v1` inline, `v1::sys` divided | `::legacy::v1::sys`: accepted. `::legacy::sys`: accepted. `sys`: ambiguous | qualifier `[legacy, v1]`, whole `[legacy, v1, sys]`; names certified as written |
| S8 | unnamed namespace in the moved part | accepted | names certified as written |
| S10 | later `sys::keep()`, `sys::mv()` | `sys::keep()`: ambiguous. `::legacy::sys::keep()`: accepted | `sys` qualifier rows `QualifierUnstable`; `keep` with the qualifier replaced `[legacy, sys]`, `mv` `[acme, sys]` |
| S11 | `struct stat` stays, `stat(int)` moves | `stat(0)` as written: "reference to 'stat' is ambiguous". `::acme::sys::stat(0)`: accepted | `stat(0)` **certified as written**: wrong, §7.1(a) |
| S12 | call found by ADL only | accepted with and without the directives | not a directive question |
| S13 | D inside a moved opening | not compiled | D read by its text as the moved part: certified as written, qualifier `[acme]`; `::legacy::sys` on its row `QualifierUnstable`; a retained name certifies as written only after `::legacy::sys` is added |
| S14 | `using namespace sys::deep;`, `deep` stays whole, `sys` divided | `sys::deep`: ambiguous. `::legacy::sys::deep`: accepted | as written `QualifierUnstable`, qualifier `[legacy, sys]`, whole `[legacy, sys, deep]`; names certified |
| S17 | the retained part opens after D | `::legacy::sys` at D: "no namespace named 'sys' in namespace 'legacy'" | D read by its text as the moved part; `keep()` `QualifierUnstable` as written |
| S18 | D written by a macro, `::acme` added before it | "reference to 'sys' is ambiguous" | never read by a respelling; lookups through it `NoEvidence`. One site is ordered wrongly: §7.1(b) |
| S19 | `legacy` is a macro at D | not compiled | every form `QualifierUnstable`; D dangles; names `NoEvidence` as written, rooted certified |
| S21 | D inside `outer`, which has its own `legacy::sys` | unrooted `legacy::sys`: accepted, **binds `outer::legacy::sys`**. Rooted: accepted, right namespace | unrooted `QualifierUnstable`, rooted `[legacy]` |
| S22 | literal operators `_keep` (stays) and `_mv` (moves) in a divided namespace | paired: accepted. Not paired: "no matching literal operator" | `UdSuffix` rows answer `NoNameToken`, §7.1(c) |

## 4. Reuse

| piece | where | change |
|---|---|---|
| reading a directive | `OpeningSplit::resolve_written_target` (kiln_ast, split projection) | arm 3 next to arm 2: the part is `renamed_whole(N)` or else the retained part of N; one shared rooted-path check and one insert into the `renamed` mark |
| "read by a respelling" | `split_directive_renamed`, the `renamed` set | covers arm 3; no new state |
| dangling | `with_dangling_directives`, the session-build loop over `uncertifiable_renamed_directives` | unchanged code; it now visits arm-3 directives because the candidate set is wider |
| candidates | `split_renamed_directive_candidates` | filter is "the nominee is renamed whole or keeps a retained part in a split opening's tree" instead of "renamed whole" |
| row check | `renamed_directive` → `renamed_directive_spelling` (driver) | `renamed_directive` asks `split_directive_renamed` first, so a directive read as its retained part is checked against that part exactly like a renamed one |
| row target | `respell_admissible_projected` | `directive_target`: K-1's whole-nomination target, else the enclosing namespace of the part D nominates |
| lookups through D | projected qualified and unqualified lookup | none: they read the edge |
| retained openings and wrap segments | `with_retained_openings`, `with_split_segments` | none: both build the same `OpeningSplit`, so one change serves both (the segment session is the test of §6) |
| added directives | `AddedUsingDirective`, `validate_added_directives` | none |

Cost. K-1's session-build check visited the directives whose nominee is renamed whole. It now visits every written
directive whose nominee is a namespace of a split opening's tree: one nomination lookup each (cached, and the first
lookup through the directive would have paid for it), plus two `respell_admissible` calls for each directive actually
read by a respelling. A unit in which no directive nominates into the tree still resolves none.

## 5. Plan

### 5.1 Steps

1. **Projection, arm 3.** In `resolve_written_target`, after the text arm: select the part (`renamed_whole` or the
   retained part: the namespace is affected by the split and `Real(N)` has at least one retained start), then the
   existing guards and the rooted-path check, written once for both arms.
2. **Candidates.** Widen `split_renamed_directive_candidates` as in §4 and update its cost guard test: every directive
   that nominates into the split tree is a candidate, one that nominates outside is not.
3. **Row check.** `renamed_directive` takes its nominee from `split_directive_renamed` first, then the moved part read
   by text as today.
4. **Row target.** `NamespaceLookupAt::split_directive_owner(directive)`: the parent of `split_directive_nominee`.
   `respell_admissible_projected` uses it on `UsingDirective` rows of split sessions when K-1's whole-nomination target
   does not apply.
5. **Listing.** `RequalSession::respelled_directives()`.
6. **Tests** of §5.2.
7. **Spec** text of §5.3.

Not in this change, each its own fix: §7.1 (a), (b), (c).

### 5.2 Test matrix

All at compat 19 and 22. "certified / refused" are twins on one source. Rows marked P are in the prototype.

| # | case | certified | refused |
|---|---|---|---|
| 1 P | headline, retained-openings session, moved part added after D and at D | D2 qualifier `[legacy]` rooted and unrooted, whole `[legacy, sys]`; four names as written | D2 as written |
| 2 P | headline, only `::acme` added | D2 as in 1; retained names as written | `moving_sys` as written |
| 3 P | headline, nothing added | D2 as written; D2 not listed | `owned_fn`, `moving_sys` as written; whole form on D2 |
| 4 P | the row accepts only the part the session reads | `::legacy::sys` on D2 | `::acme::sys` on D2 (text arm and arm 3); `::legacy::sys` on a directive read as the moved part |
| 5 P | `respelled_directives()` | lists D2 once `::acme` is added | empty with nothing added |
| 6 P | D inside the tree (S4) | `keep()` as written; `v` rooted `[acme, sys]` | `v(0L)` as written, with and without the addition |
| 7 P | transitive (S6) | `mv()` as written with the addition in `hub` | `mv()` as written without it |
| 8 P | inline namespace (S7) | qualifier `[legacy, v1]` | written `sys` |
| 9 P | nominee below the divided namespace (S14) | qualifier `[legacy, sys]`, whole `[legacy, sys, deep]` | written `sys::deep` |
| 10 P | later qualified names (S10) | leaf rows with the qualifier replaced | `sys::keep`, `sys::mv` as written |
| 11 P | retained part opens later (S17) | D as written, read as the moved part | `keep()` as written |
| 12 P | macro component at D (S19) | names rooted | every form of D; names as written `NoEvidence` |
| 13 P | unrooted binds elsewhere (S21) | rooted | unrooted |
| 14 P | segment session, three directives (§6) | each row definite: see §6 | `endian::read`, `endian::other` as written |
| 15 P | candidates cost guard | directives into the tree | a directive that nominates outside |
| 16 | headline in a `with_split_segments` session with the moved declarations as segments | as 1 | as 1 |
| 17 | D written by a macro, `::acme` added at an earlier site (S18) | names rooted | names as written `NoEvidence`; D not listed |
| 18 | block-scope D (S5) | D whole `[legacy, sys]`; names rooted | D as written; names as written |
| 19 | unnamed namespace in the moved part (S8) | names as written | none |
| 20 | D in a header the unit includes, nominee divided, `::acme` added before the include | D listed, respelling certified | D as written |
| 21 | two divided nominees, the second named through the first (`using namespace sys; using namespace inner;`) | both listed, both respelled | the second when the first dangles (fixpoint) |
| 22 | K-1 regression set | unchanged answers | unchanged answers |

The prototype also passes the two existing requalification test crates unchanged except for row 15.

### 5.3 Spec text (spec/ast.md, the WP-5136 paragraphs)

Replace "A directive also dangles when it is written in a macro expansion, or when its nominee keeps a part on the
`Retained` side (that part is then what its text finds). Namespace aliases keep resolving by their text." with:

> A directive written in a macro expansion is never read by a respelling: its text alone decides its nomination.
> Namespace aliases keep resolving by their text.
>
> A written `using namespace` directive whose nominee keeps a part on the `Retained` side is read as follows
> (WP-5160). If its written text, looked up at the directive after every written and added directive before it,
> nominates exactly one part of its nominee, the directive nominates that part: the retained part, or the moved part
> where only that is visible. Otherwise (the text finds both parts once an added directive nominates the new root, or
> finds another namespace, or none) the directive keeps nominating **the retained part**, on the conditions of the
> renamed case: the rooted path of the retained part nominates it at the directive, and some respelling of the whole
> nomination certifies on the directive's row, else the directive dangles. The client respells such a directive. The
> moved part of the nominee is nominated only by a directive the client adds (`AddedUsingDirective`); the session
> implies none. A name of the moved part that code finds through the written directive refuses as written unless an
> added directive makes it visible there.
>
> `RequalSession::respelled_directives` lists the `UsingDirective` rows of the directives the session reads by a
> respelling, renamed or retained. The session's answers hold for an edit that respells each of them with a spelling
> certified on its row. An edit that leaves one as written is not certified.

In the cost sentence, replace "The check visits only the directives whose original nominee the split renames" by "…
whose original nominee is a namespace of a split opening's tree (the split renames it or can divide it)", and "no
directive nominates a renamed namespace" by "no directive nominates into that tree".

In the accessor paragraph add: "`split_directive_owner` returns the projected namespace that encloses the part a
written directive nominates."

Replace the lead of the row bullets, "`respell_admissible` on the `UsingDirective` row of a directive whose nominee
the split moves checks a proposed spelling", by "… of a directive the session reads by a respelling, or reads by its
text as a moved part, checks a proposed spelling against the part the session reads it as nominating", and add after
the bullets:

> `respell_admissible_projected` on a `UsingDirective` row of a split session does not use `projected_ref_owner`,
> which refuses a divided namespace. Up to the number of named qualifier components its target is the namespace that
> encloses the part the directive nominates; with all components replaced the answer is the qualifier to write
> (`[legacy]` for `using namespace sys;` read as `legacy::sys`, written `::legacy::sys` when rooted). A spelling that
> nominates the other part of a divided nominee refuses with `QualifierUnstable`.

In the WP-4735 section, after "split namespaces", add: "(the `UsingDirective` row of a split session is the exception
for `respell_admissible_projected` only, above)".

## 6. The secondary question

Shape: `using namespace legacy; using namespace legacy::support; using namespace msgpack;` in a unit where
`legacy::support::endian::read` and `legacy::msgpack::Reader` stay and `endian::other`, `msgpack::Endianness` and
`legacy::endianness` move, as a segment session over two headers.

It is this gap. The third directive's nominee `legacy::msgpack` is divided. Without an added directive every row has a
definite answer today. As soon as `::acme` is added before the third directive, its written `msgpack` finds two parts,
the directive is unreadable (G1), and every row after it that looks a name up through the global namespace answers
`NoEvidence` as written and in the unrooted projected form: `Reader::`, `endian::`, `other`, `read`, `Endianness`.
The refusal is not wholesale by design; one directive poisons the scope it is written in.

With arm 3 the same session (additions `::acme`, `::acme::support`, `::acme::msgpack`) answers each row:

| row | as written | projected |
|---|---|---|
| `msgpack` (directive) | `QualifierUnstable`; listed | qualifier `[legacy]`, whole `[legacy, msgpack]` |
| `legacy::support` (directive) | certified | |
| `Reader::` | certified | `[legacy, msgpack]` |
| `Endianness` | certified | `[acme, msgpack]` |
| `endian::` of `endian::read`, `endian::other` | `QualifierUnstable`: `endian` is divided and both parts are nominated | |
| `read` | `QualifierUnstable` | unrooted `[legacy, support, endian]` |
| `other` | `QualifierUnstable` | `[acme, support, endian]` |

In the run with only `::acme` added, `endian::read` certifies as written and only `endian::other` needs its
qualifier: the client need not nominate `::acme::support` at all. No separate "split session refuses `NoEvidence` wholesale" fix is needed for this shape. Other sources of
`NoEvidence` in a split session (a block-scope directive, a directive that dangles) are unchanged and intended.

## 7. Limits

- **Block scope.** Added directives are namespace-scope only, so the moved part of a nominee of a block-scope
  directive cannot be nominated there. The directive's row is respelled; names in that block refuse as written and
  certify qualified.
- **Aliases.** `namespace s = legacy::sys;` keeps resolving by its text and names the retained part. A directive or
  qualifier through `s` was not probed.
- **The retained part opens after D** (S17): no respelling can name it at D. The directive is read as the moved part
  if its text finds that, else it is unreadable.
- **Roots that are not members of one namespace** (`--from x::legacy --to acme`): Lemma P does not hold; the row
  check does not depend on it. Not probed.
- **Templates.** A dependent name refuses as before (`DependentName`). A non-dependent name in a template definition
  is a row at its definition and is checked there.
- **Cost** on a large unit was not measured. The count is in §4.
- **The in-place declarator queries** were not examined beyond their existing tests, which pass with the prototype.
- **The full gate** was not run on the prototype: the two requalification test crates of the driver, the namespace
  lookup unit tests and the lints of the two crates were.

### 7.1 Defects found next to this work

(a) **A type and a non-type of one name in two namespaces.** `namespace legacy { struct stat{}; }` stays,
`int stat(int)` moves, `using namespace legacy; using namespace ::acme; stat(0)`: both compilers and kiln's own front
end reject T′ ("reference to 'stat' is ambiguous"). The session certifies `stat(0)` as written. The projected unqualified lookup
merges the entries of all namespaces nominated at one level before it classifies them, which is the likely cause: the
function then hides the class as if both were in one namespace, and that rule holds only within one namespace. It reproduces at the root with no
divided nominee, so it predates this design; a divided namespace makes it more reachable (S11).

(b) **An added directive at the site of a macro invocation that writes a using-directive.** The spec says an added
directive takes effect before an existing token at its position. With `USE_SYS` expanding to `using namespace sys;`
and `::acme` added at the invocation, the projection resolves the macro's directive first, so its `sys` is not
ambiguous in P while it is in T′. An earlier site gives the right answer (`NoEvidence`).

(c) **Operators and literal suffixes.** `Operator` and `UdSuffix` rows answer `NoNameToken` to the spelling query
(they have no name to respell), so a use that finds its operator or literal operator through a using-directive has no as-written check in any session.
Lemma P covers a paired directive outside the tree. A directive inside the tree (this design and K-1) is not covered:
the client needs an as-written check for these rows, or must treat such a use as a refusal. The written-reference
table records the directive a lookup went through, so the rows concerned can be identified.

## 8. Open questions

1. Should `respelled_directives()` also carry the certified whole-nomination spelling, so the client needs no second
   query per listed row? It costs nothing: the session computed it to decide that the directive does not dangle.
2. Should the session refuse to build when a directive read by a respelling is in a file the plan cannot edit? The
   session does not know which files are editable today; guarantee 2 leaves it to the client.
3. §7.1(c): is an as-written query for `Operator` and `UdSuffix` rows wanted before this lands, or is "pair outside the
   tree, refuse inside" acceptable for the first use?
4. Should the whole-nomination form answer for a directive read by its text as the retained part as well (today, and
   here, it answers `UnsupportedForm` there and the qualifier form answers)?
5. A position-aware arm for S17 ("the part that is open at D") would let a directive before the retained part nominate
   the moved part even when its text does not find it. No request needs it yet.
