# WP-4032 addendum: placement admissibility and requalified pastes in the namespace view

Extends `docs/design/ns-view-tags.md` (§5.5 items 2 and 3, accepted by the client with three additions). Basis: the
same PR head, spec/ast.md §4.3.1, the preprocessing record (spec/pp.md), the declaration-extent table (§19), the
written-reference table (§18), the exact path (§4.3.2-§4.3.3) and its written-reference projection ("stage H").
Clause names are the working draft's. Nothing lands from this note.

## 0. Decisions
- **Placement (C-C):** a new query, `placement_admissible`, decides whether a file offset is a point where a moved
  extent may be pasted. The client does not judge live text. Eleven closed reasons, deny by default (§1).
- **Requalification (C-D), spec:** the view answers for the unmodified extent, full stop. It gains one stated
  invariant (V-decl, §2.1) from which non-interference follows. Which qualifier is right is never a view answer: the
  exact path certifies it and stage H gives the row verdict (§2).
- **Tags:** `tag_name_stable` stays per name and as written. A qualifier on an elaborated row is outside the view.
  The view's part is one prohibition and one guarantee: a row that declared (or found a tag that only moved uses
  declare) must not be qualified; a row under arm F may be, and no other answer changes (§3).
- **Non-interference:** holds for every answer the view gives (sets of declarations), fails only through four
  declaring forms and one preprocessor channel, each enumerated and denied by a second query, `requal_admissible`
  (§4, §5). Selection-level effects (ADL, overloads) are real but are not view answers; stage H owns them.
- **Plan:** PR A is unchanged. PR B gains one exported helper. Two new rows (the two queries), and four conditions on
  the exact path and stage H (§6).

## 1. `placement_admissible` (C-C)
```rust
pub fn placement_admissible(ast: &Ast, sm: &SourceManager, pp: &PpRecord, file: FileId, offset: u32)
    -> Result<Placement, PlacementReason>
pub struct Placement { pub opening: DeclId,   // the Namespace declaration of the opening, or the translation unit
                       pub prev: Option<DeclId>, pub next: Option<DeclId> }   // neighbouring members, if any
pub enum PlacementReason { NotInUnit, NotEditable, MultipleInstances, OutsideIncludeGuard, SkippedGroup,
    InsideMacroInvocation, InsideDirective, InsideComment, NotMemberBoundary, InsideLinkageOrExport,
    OpeningSpansFiles, UnknownText, NoRecord }
```
It lives beside the exact-path entry points: it needs the extent table, the source manager and the preprocessing
record, and `kiln_ast` does not see the record. `Ok` carries the opening so that the client (and the harness) can
check "is an opening of the destination" and "at or after the floor" by comparison; the query itself takes neither.

### 1.1 Rule
An offset `o` of `file` is admissible when every step holds, in this order (the first failure is the reason):
1. **One live instance.** `file` was entered from source in this unit (`NotInUnit`; a file only in a precompiled
   prefix or module image: `NotEditable`). Among its entered instances, exactly one has `o` in live text
   (`cond_at` gives no row, or every enclosing row is `Taken`). None: `SkippedGroup`. Two or more:
   `MultipleInstances` (one paste would be read twice; the view models one declaration).
2. **Guarded.** If more than one inclusion directive of the unit resolves to `file` (any outcome, so `SkippedOnce`
   and guard skips count), `o` lies inside the group of the file's recognized include guard, or the file has
   `#pragma once`. Else `OutsideIncludeGuard`: text outside the guard defeats the skip, so P′ would enter the file
   again and read the paste again.
3. **Not in an invocation.** `o` is not strictly inside the file range of an outermost macro invocation (macro name
   through its last token or closing parenthesis). Else `InsideMacroInvocation`.
4. **Opening.** Let `O` be the innermost namespace opening of this instance with `lbrace_end <= o <= rbrace_start`,
   or the translation unit when there is none and the instance is entered at top level (recursively: its
   `#include` is itself outside every declaration and every brace of its includer). An instance entered inside a
   namespace body or a declaration: `OpeningSpansFiles`; so is an opening whose braces are not both in this
   instance. Braces made by macros count by the file range of their outermost invocation. If a linkage-specification
   block or an `export` block encloses `o` more closely than `O`, or `O` itself is declared in one that the
   destination's other openings are not: `InsideLinkageOrExport`.
5. **Member boundary.** `o` is not strictly inside the full extent (for a macro-made member: its invocation range)
   of a declaration whose lexical parent is `O`. Else `NotMemberBoundary`. This covers class, function and
   enumeration bodies, initializers, a nested namespace's header, and two members made by one invocation.
6. **Clean gap.** The text between `prev`'s end (or `O`'s `{`) and `next`'s start (or `O`'s `}`) is lexed raw.
   `o` inside a comment, or at the newline that ends a `//` comment: `InsideComment`. `o` from a directive's `#`
   through its ending newline (a line splice included): `InsideDirective`. Any other live token in the gap that is
   neither `;` nor inside an outermost invocation that expands to nothing: `UnknownText` (text the extent table does
   not account for). `o` in the middle of a token cannot remain after these.
7. No record, or one without conditional rows: `NoRecord`. The structure-only record scope is enough.

The client still supplies the separators: the paste is preceded and followed by a newline. With that, steps 5-6 give
"between two member declarations, in live text" exactly: every token before `o` in the opening belongs to a complete
earlier member or is inert, and the same after.

### 1.2 Edge cases
| case | answer |
|---|---|
| just after an opening's `{`; just before its `}` | `Ok` (the two placements the harness uses) |
| before the `{`, between `namespace N` and `{` | `NotMemberBoundary` (inside `N`'s extent in the parent) |
| just after the `}` | judged in the parent opening |
| `namespace a::b::c {`: inside the braces | `Ok`, opening `c` |
| inside a nested or inline namespace of the destination | `Ok` with that nested opening: the client compares it with its destination and must not treat the parent as hit, although lookup would find the paste there |
| `extern "C" {` or `extern "C++" {` or `export {` inside the opening | `InsideLinkageOrExport` (language linkage changes the entity; `"C++"` and export are later widenings) |
| in a comment between members; at the end of a `//` line | `InsideComment` |
| on a `#include`, `#define`, `#pragma` line between members | `InsideDirective`; the line before or after is `Ok` |
| `#if 0` group between members; the dead arm of `#ifdef NDEBUG` | `SkippedGroup` |
| group opened inside one member and closed in the gap | `NotMemberBoundary` or `SkippedGroup`, whichever step meets it; never `Ok` |
| header entered twice without guard (`.def` idiom) | `MultipleInstances` |
| header included twice, guarded, offset above the `#ifndef` | `OutsideIncludeGuard` |
| member made by a macro (`DECLARE(x)`) as neighbour | boundary at the invocation's edges; between two members of one invocation: `InsideMacroInvocation` |
| body wrapped by a function-like macro (`WRAP( a; b; )`) | `InsideMacroInvocation` |
| body file included inside `namespace N {` | `OpeningSpansFiles` |
| empty opening, offset between the braces | `Ok`, `prev` and `next` both `None` |

Pragma regions (`pack`, visibility, attribute push) are not checked, as in rule L-pp: they change no lookup, and
certification sees the ones that reach a signature.

### 1.3 Data and cost
- Exists: `PpRecord::cond_at` with outcomes and per-instance rows; inclusion rows with outcomes and
  `instances_of`; the guard flag on conditional rows; `#pragma once` rows; per-opening namespace rows with both
  braces; declaration extents with file ranges through macros; the outermost-invocation span index (built for the
  view when extents and written references are on).
- New: a unit-layer index of the extents of declarations whose lexical parent is a namespace opening, the
  translation unit, a linkage-specification or an export block, sorted by (instance, start). Built once per unit,
  O(n log n), 12 bytes per namespace-scope declaration; stamped like the view's unit layer.
- Per query: three binary searches, a walk up the include stack (depth), and a raw lex of one gap. Microseconds.

### 1.4 Soundness and the harness case
The query narrows the contract's "every placement" to "every placement for which the query answers `Ok`, in an
opening of the destination, at or after the floor". A client that pastes elsewhere is outside the contract; the
exact path still refuses it, because P′ is really parsed.

Harness (two tests on one unit; the second needs the certifying exact path):
```cpp
namespace S { void f(); }
namespace T {
#if 0
/*o1*/
#endif
/*o2*/ }
int use = (T::f(), 0);          // only in P′
```
1. `placement_admissible(o1)` is `Err(SkippedGroup)`; `placement_admissible(o2)` is `Ok { opening: T }`.
2. The view, `f` moved to `T`: `T::f` is found. Exact path with the paste at `o1`: the moved declaration has no
   counterpart in P′ (kiln and clang 19: `no member named 'f' in namespace 'T'`), so it is unmapped with the
   existing closed reason and the helper's `T::f` is empty: a certified mismatch with the view, never silence.
   With the paste at `o2` the pair certifies and the helper agrees with the view.
Generator: every offset of small units (members, comments, directives, groups, macros) is classified; for each
`Ok` the differential harness pastes there, for each `Err` class one fixed unit shows P′ differing from the view.

## 2. Requalified pastes (C-D): the spec text
Terms. A *row* is a written-reference row inside a moved extent. Its *leader* is the first name of the (possibly
qualified) name it belongs to. A *requalification* inserts a nested-name-specifier `Q::` naming a namespace path
directly before a leader token. P′ is the paste of the unmodified extents; P″ is P′ with the insertions.

### 2.1 Draft for §4.3.1 (contract, after "for every placement")
> **Pasted text.** The pasted text of an added declaration is its extent's file text, comments and whitespace aside
> (P′). The view answers for P′ and for no other text.
>
> **Declarative bindings (V-decl).** An `Ok` answer reads the pasted declarations only through their *declarative
> rows*: the rows of a signature, a using-declarator, a using-directive, a namespace-alias-definition, a
> specialization target, a friend target and an elaborated-type-specifier that can declare. For each such row it has
> proved that the row names, at every placement, the image of the entity it named in the unit; otherwise the query
> is refused. No answer depends on a row of a body, an initializer or a default argument.
>
> **Requalified pastes.** A client may paste P″: P′ with namespace qualifiers inserted before leader tokens for
> which `requal_admissible` answers `Ok`. The view makes no statement about what an inserted qualifier finds. That
> is established on the exact path: the edited program is certified, and the written-reference projection gives
> each requalified row the verdict `Same` against the unit. If every requalified row has that verdict, every `Ok`
> answer of the view for P′ is also the plain answer on P″. A refusal stays a refusal. An insertion at a row for
> which `requal_admissible` answers `Err` voids the view's answers for that view.

V-decl is how the stability tables and the recomputed using-declarations are already written (a using-declaration
keeps "the namespace its qualifier named in the unit" and is refused when its written name may change); the text
makes it a stated invariant instead of a property of each rule. It was checked by reading, not by test (§7).

### 2.2 `requal_admissible`
```rust
pub fn requal_admissible(session, row: RefId, qualifier: &[Symbol], rooted: bool) -> Result<(), RequalReason>
pub enum RequalReason { NotLeader, NoNameToken, InsideMacroInvocation, DependentName, InjectedClassName,
    NotNamespaceMember, HiddenEntity, DeclaresTag, FindsMovedTag, DeclaratorId, FriendDeclares, DeclarativeRow,
    QualifierUnstable, GccPortability, QualifierGlues, QualifierIsMacro(Symbol), TriviaInExtent, UnsupportedForm,
    NoEvidence }
```
An allow-list. `Ok` needs all of:
- **Form.** Lookup kind `Unqualified`; role `Type`, `Template`, `Expr`, `Concept`, an F-arm `Elaborated` row (§3),
  or the namespace or class leader (`Nns`) of a name used in an expression or a type. The name token is spelled in
  the file outside every macro invocation. Not `REF_DEPENDENT`; not `Injected`; not after `~`; not an operator,
  literal-suffix, conversion or other token-less row (`NoNameToken`). Anything unlisted: `UnsupportedForm`.
- **Entity.** The entity named in the unit is a namespace member that qualified lookup can find: not a local, a
  class member, a template parameter (`NotNamespaceMember`); not a hidden friend or a block `extern`
  (`HiddenEntity`).
- **Not declaring.** Not the declared name of the pasted declaration (`DeclaratorId`); not a friend's declarator
  or `friend class-key identifier` (`FriendDeclares`); not a tag row of §3's forbidden classes; not a row of a
  using-declarator, using-directive, alias-definition, specialization target or qualified declarator-id
  (`DeclarativeRow`: stage 0 denies them all; under V-decl some are harmless, a later widening).
- **Qualifier.** Each component is a namespace name (no alias, no class). Rooted, or the first component is the
  only namespace, type or template of its name on the destination's chain in the model (the D-arm upper bound,
  [basic.lookup.qual.general]/1) and its first opening precedes every admissible placement. Later components
  resolve under the view (`resolve_ns_path`). Else `QualifierUnstable`. A rooted qualifier needs the token before
  the leader to be none of identifier, `>`, `>>`, `)`: `A ::N::C::* p;` reads as `A::N::C` (kiln and clang 19
  reject it; `A N::C::* p;` is accepted). Else `QualifierGlues`. No component is a defined macro at any admissible
  placement, by PP2's event index (`QualifierIsMacro`): the inserted identifiers are not in `N(X)`.

The query does not check that `Q::name` finds the right entity. A client can pre-screen with the view's own
`lookup_in_namespace(Q, name)`, which is the end-of-unit answer for ordinary lookup; it is not position-aware and
not the type-only lookup, so it is a hint. Stage H decides.

## 3. Tags (decision for C-D on elaborated rows)
**Decision: outside the view.** `tag_name_stable(n)` answers for the text as written. The view never answers what
`struct Q::n` finds. It classifies each elaborated-use row of a moved extent for `requal_admissible`:

| row in the unit | arm for `n` at the destination | qualifier insertion |
|---|---|---|
| `Declared(E)` | D | `DeclaresTag`: never. A qualified elaborated-type-specifier does not declare ([dcl.type.elab]); P″ is ill-formed at every placement (RQ2) |
| `Found(E)`, every declaration of `E` is a moved elaborated use ("finds its own") | D | `FindsMovedTag`: never. Which use declares depends on the paste order; the qualified one is ill-formed when pasted first (RQ1) |
| `Found(E)` | F | allowed; no other answer changes (below) |
| any | neither (name unstable) | allowed textually; the view has refused `n` and keeps refusing |

*Proof for F rows.* Under F a retained ordinary declaration of a type named `n` precedes every placement on the
destination's chain, so the row as written finds a type and declares nothing. Qualified, it declares nothing by
rule. P′ and P″ therefore hold the same declarations; the tag-set invariant, which is all the view reads from an
elaborated use, is untouched. Only the row's own binding differs, and that is the stage-H verdict (RQ3). ∎

Why not answer both forms:
- the qualified form is the type-only qualified lookup ([basic.lookup.elab]), which §4.3.1 excludes by rule; it
  would be a new lookup mode with its own oracle;
- "the qualifier" is not canonical (rooted or relative, through inline namespaces, by any enclosing path), so the
  view would answer for a text the client has not shown it;
- the last row of the table is the only case where an answer would add something (a qualified use can no longer
  declare, so an unstable name becomes stable). That is a real widening, but it makes the view's P′ depend on an
  insertion list, against §2.1. It is a later row with a view input, not stage 0.

**Evidence table.** No new column. The elaborated-use table of the tags note already records `site`, `name`,
`outcome` and `target`. Needed from it: (1) the classification above, which is `outcome` plus "does `E` have a
declaration that is not an elaborated-use row", read from the name index; (2) `site` equal to the name token's
location for a file-spelled token, so a row joins its written-reference row by location; (3) the table built for
P″ too, so certification can compare: a requalified site has no row in P″ (a qualified use is not a row), every
other row keeps its outcome under the shift, and **no `Declared` row appears that the unit did not have**. A new
one is a certification failure with a closed reason.

## 4. Non-interference
**Theorem.** Let the view answer `Ok` for a query on V. Let P″ insert qualifiers at rows R, each `Ok` by
`requal_admissible`, and let P″ be well-formed with stage-H verdict `Same` for each row of R. Then the plain query
on P″ gives the view's answer.

*Proof.* A view answer is a function of the namespace-level state: the declarations per namespace with their
entity grouping, the tags, the using-directive closure, the using-declaration target sets, the aliases. Compare P″
with P′ token by token: they differ only by the inserted qualifiers.
1. *Preprocessing.* The insertions add identifiers that are not macros at the placement (`QualifierIsMacro`), no
   directive and no line. Every other token is P′'s.
2. *Parse.* An inserted namespace qualifier is never dependent, so it makes neither `typename` nor `template`
   necessary. A `<` after the name still opens a template-argument-list because lookup of the qualified name finds
   the template ([temp.names]/3.2), which the verdict `Same` asserts. The gluing case is denied.
3. *Declarations.* A pasted declaration declares the same names in P″: the allow-list excludes every form in which
   a qualifier changes find-or-declare into find-only (declarator-id, friend, declaring tag row) and every
   declarative row. So the two programs have the same declarations, tags, directives and aliases, textually.
4. *Bindings that the state reads.* By V-decl an `Ok` answer read only declarative rows already proved to name the
   image of their unit entity. Rows of R in a signature (a parameter type) are the remaining case: with verdict
   `Same` they name that image in P″. For such a row the view either proved the same for P′, so nothing changed, or
   it could not, and then it refused every query that reads the declaration. Grouping is therefore equal wherever
   the view answered.
5. *Everything else* an insertion changes is the row's own binding and what is computed from it: types of
   expressions, overload selection, ADL sets, member lookups in a class the row names, instantiations. None of it is
   namespace-level state. ∎

**Where it does not hold** (each denied in stage 0, or outside what the view answers):

| case | effect | handled by |
|---|---|---|
| tag row that declared in the unit; later rows that found it | the qualified row cannot declare: ill-formed, or placement-dependent | `DeclaresTag`, `FindsMovedTag` (RQ1, RQ2) |
| declared name of the pasted declaration | `void T::f() {}` in `T` needs an earlier declaration: it no longer adds `f` (RQ6) | `DeclaratorId` |
| existing qualified declarator-id (`void A::f() {}`) | meaning kept if the leader binds as before; the names after it are looked up in `A` either way | `DeclarativeRow` in stage 0 |
| `friend void f(X&);`, `friend struct Y;` | unqualified: found in or declared into the innermost enclosing namespace; qualified: must already exist, never declares (RQ7) | `FriendDeclares`; the friend rules and certification's friend target own it |
| using-declarator, using-directive, alias target | the binding is namespace-level state: a using-directive's nominee feeds every lookup through the destination | `DeclarativeRow` in stage 0 (V-decl makes binding-preserving ones harmless later) |
| qualifier's leading name unstable or ambiguous | the insertion binds differently per placement | `QualifierUnstable`; use a rooted qualifier where the syntax allows |
| name made by a macro body, or spelled in a macro argument | no file token to edit, or one token read several times, stringized or pasted | `InsideMacroInvocation`. The view still reports the change; the client cannot repair it by insertion |
| qualifier component is a macro at the placement | different tokens | `QualifierIsMacro` |
| unqualified dependent call in a moved template | qualified: bound at the definition, no ADL at instantiation; every instantiation changes (RQ9) | `DependentName` |
| injected-class-name; `p->~T()` | qualified, it names the template, or is not valid syntax | `InjectedClassName`, `UnsupportedForm` |
| a later component of the same qualified name; a member of the class the row names | their lookup scope is the row's binding | not view answers for moved text beyond rule CONTENT; stage H verdicts |
| a qualified call | ADL is switched off **for that call only**. Other rows change only through the call's selected function and its type, which `Same` pins to the unit's | stage H condition 1 (selection compared) |
| two rows in one expression (`f(g(x))`, `X<Y>`) | independent as lookups; joint as selections: the inner result type feeds the outer resolution | verify once on P″ with all insertions; verdicts are for the whole edit, not per insertion |
| wrong qualifier | can change the parse and still compile: `W::f<a>(x)` with `W::f` a variable is two comparisons (RQ5; kiln and clang 19 accept) | the row vanishes or is `Changed` in stage H |
| `X<::N::T>` | fine since `<::` stopped being a digraph start ([lex.pptoken]); write a space anyway | client formatting |

Probes (kiln and clang 19 agree on each; view answers are the designed ones, see §7):

| probe | P″ | outcome |
|---|---|---|
| RQ1 | `namespace T { void g(struct T::Op*); void f(struct Op*); }` and with `f` first | error `no struct named 'Op' in namespace 'T'`; accepted with `f` first |
| RQ2 | `namespace T { void f(struct T::Op*); }` | same error at every placement |
| RQ3 | `struct Plain{}; namespace S{ struct Plain{int s;}; } namespace T{ void f(struct S::Plain* p){ p->s = 1; } }` | accepted, no `T::Plain`; unqualified, `p->s` is an error (binds `::Plain`). View: `T::Plain` empty in both |
| RQ5 | `namespace M{ struct X{}; template<class T> int f(X); }` then `f<int>(x)` and `M::f<int>(x)` | both accepted; no `template` keyword needed |
| RQ6 | `namespace T { void T::f() {} }`; with `void f();` first | error `does not match any declaration`; accepted with a warning |
| RQ7 | `namespace S{ struct X; } namespace T{ struct X{ friend int S::f(X&); }; }` | error `does not match any declaration in namespace 'S'` |
| RQ9 | `template<class T> int call(T t){ return ::M::f(t); }` with `M::f` declared later | error; unqualified, accepted |

## 5. Harness
- **Theorem test.** `moved_sources` gains a variant that inserts a rooted qualifier at every row for which
  `requal_admissible` is `Ok` and whose unit entity has a namespace path, at both extreme placements. Every query
  the view answered `Ok` must equal the plain query on P″ whenever P″ is accepted. This tests §4 directly.
- **Negative twins**, one per `RequalReason` that names a semantic effect (RQ1, RQ2, RQ6, RQ7, RQ9, the macro
  qualifier, the gluing case): the insertion is made anyway and the test asserts that P″ is rejected or that some
  plain answer differs from the view.
- **Placement:** §1.4.

## 6. Effect on the round-4 plan
- **PR A (in progress): no change.** The evidence table needs no column (§3). The name index it already has serves
  the classification.
- **PR B (PP2, PP3, event index, reasons):** export "macro state of a name at a point" from the event index, for
  `QualifierIsMacro`. The §2.1 paragraphs travel with PR B's other contract edits (text only).
- **New row 1: `placement_admissible`** (§1). Independent of A and B: it reads tables that exist. Its
  certification test waits for the certifying exact path.
- **New row 2: `requal_admissible`**, the row classification of §3 and the theorem test (§2.2, §5). After A (table)
  and B (macro state).
- **Conditions on the exact path and stage H** (to their rows, not new ones):
  1. a moved block whose pasted text carries insertions: interiors map by a piecewise shift through the declared
     insertions, not one rigid shift;
  2. projection: rows of an inserted qualifier get a closed "inserted by the edit" class (the dual of "removed by
     the edit"), so totality holds;
  3. projection: a requalified row is compared by its found or selected entity only; lookup kind, route and the
     unselected candidates differ by construction and do not make it `Changed`;
  4. certification compares the elaborated-use tables (§3, "no new `Declared` row").
- **Later widenings:** binding-preserving insertions on declarative rows; macro-argument tokens read exactly once;
  `extern "C++"` and export blocks as placements; openings that span files; the view input that turns a qualified
  tag row into a stable name.

## 7. Not verified
- Neither query is prototyped. The view answers quoted for the probes are what the rules give; only the P″
  outcomes were run (kiln and clang 19, `-std=c++26`).
- V-decl is read from §4.3.1's rules (stability tables, recomputed using-declarations, added using-declarations).
  No rule was found that answers with a changed binding, but the spec was not audited line by line for it, and the
  theorem rests on it. The theorem test of §5 is the check.
- `OutsideIncludeGuard` assumes kiln's guard recognition matches what a later run does with text outside the
  guard; the multiple-inclusion rule was read, not run.
- Step 6 assumes every namespace-scope declaration with text has an extent row. `UnknownText` is the fail-closed
  answer where one does not (empty-declarations aside); its frequency on real code is unmeasured.
- The allow-list of roles in §2.2 was not checked against every role and flag of the written-reference table; the
  catch-all is `UnsupportedForm`.
- Column-sensitive values (`source_location::current().column()`) change with an insertion; like `__LINE__` they
  are values, not lookups, and are left to certification.
- No new hole on main was run in this round. Two contract gaps are new and are closed by §1: a paste above an
  include guard in a header included more than once, and a paste into a header entered more than once, both of
  which the view's model (one pasted declaration) does not describe and the differential harness cannot spell.
