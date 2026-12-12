# Renaming a namespace below the top level (WP-5164)

The requalification API certifies the spellings of a namespace rename
`legacy` to `acme`. Its in-place projection (`RequalSession::
with_retained_openings`, `with_split_segments`) renames only an outermost
namespace: the destination root is a new name at global scope. A rule whose
paths have more than one segment, `outer::legacy` to `outer::acme`, has no
session there:

```cpp
namespace outer {
namespace legacy { int f16(); }
int u() { return legacy::f16(); }     // wanted: acme::f16()
}
int g() { return outer::legacy::f16(); }   // wanted: outer::acme::f16()
```

This design makes the renamed namespace of that projection a parameter. The
root of a plan is any named namespace; the destination is a new member, with
the new name, of the namespace that holds the root. Segments, cuts, added
using-directives, projected owners, rule K-1 and the rules of the two
sibling designs (K-2 of WP-5160; E, D, S, O, M and H of WP-5162) apply to it
as they are, because they are stated on the namespaces of the projected tree
and not on its depth. Two things are added that the top level did not need:
a spelling query for a path that is not the full path from the global
namespace (`acme::f16` inside `outer`), and a rule for a namespace alias of
the renamed namespace.

A prototype of the projection, the session constructor, the spelling query
and the alias rule is in `wp-5164-nested-namespace-rename.prototype.diff`.
Every claim below that says "prototype" was run on it, for the dialect
baselines 19 and 22, and every edited source it names was compiled by clang
19 and clang 22. The requalification suites that exist today pass on the
prototype unchanged.

## 0. Decisions

1. **One mechanism.** The split projection takes its root as an input: a
   named namespace `R` that is not inline, at any depth. `E` is the
   namespace `R` is a member of. The destination root is a namespace named
   `n`, a new member of `E`. Below it the destination mirrors the tree
   below `R`, as today. There is no second projection (rule R, section 3).
2. **The session names the root as an entity.**
   `RequalSession::with_nested_split_segments(ast, sm, pp, root,
   edited_openings, segments, new_name, added)`. `with_split_segments` and
   `with_retained_openings` are this constructor with the outermost
   namespace of the openings as the root; their answers do not change.
3. **What a rule of N segments means.** `from` and `to` are paths of the
   same length that differ in exactly one component. That component's
   namespace is the root. If it is the last component, the namespace is
   renamed whole (`outer::legacy` to `outer::acme`). If it is an earlier
   one, its namespace is divided and the openings of the `from` namespace
   are the part that moves (`top::a::legacy` to `top::b::legacy`). A change
   of depth, a change of two components, an existing destination and an
   inline or unnamed root are refused, each for a reason (section 2).
4. **The new name must be new in `E`.** `n` names no declaration in `E` or
   in a member of `E`'s inline namespace set at the end of the unit
   (`QualifierUnstable`). A declaration of `n` anywhere else does not refuse
   the session: the rows it affects refuse (rule F, section 3.2).
5. **Short spellings are proposed by the caller and certified by kiln.**
   `respell_admissible_written(session, row, replaced, target, written,
   rooted)` certifies the components the caller gives when the edited
   program's lookup at the site resolves them to `target` and the name keeps
   its meaning. `acme::f16` inside `outer`, `outer::acme::f16` where an
   inline namespace is omitted, and a spelling that keeps a written alias
   are instances. `respell_admissible` keeps returning the full path
   (rule W, section 4).
6. **Inline and unnamed namespaces.** Above the root they are supported.
   The root itself may be neither. A root opening reached through an omitted
   inline parent is refused. Below the root nothing changes (section 5).
7. **Every form of a root opening renames one token**: the name in its own
   header or its component of a nested-namespace-definition. A cut closes
   and reopens from the root opening down; components above the root that
   share its brace are written again unchanged (section 6).
8. **Using-directives.** K-1 and K-2 apply unchanged. K-1's test "some
   respelling of the directive certifies" also tries the spellings that
   start at an enclosing namespace (section 7.1).
9. **Namespace aliases (rule A).** A written alias of a namespace that the
   plan renames whole keeps designating the renamed namespace, as K-1 says
   for a directive. Its row is respelled; without a certifiable respelling
   it dangles. This replaces "aliases keep resolving by their text" for that
   case only, and it applies at the top level too (section 7.2).
10. **Using-declarations** need no rule. Their rows respell as any
    qualified name does (section 7.3). **Declarator-ids** of moved members
    written outside the root openings keep their own query family, which
    takes the root in a step of its own (section 7.4).
11. **A divided nested namespace is in scope.** Cuts inside a root below
    the top level are the same code as the rename of the root (section 6.2).
12. **The whole-namespace counterfactual (`rename_ns`) is unchanged.** It
    already answers a whole nested rename with full paths, and it stays the
    family for a rename that adds a level or merges into an existing
    namespace. Where both families answer, they must agree (section 8.3).

## 1. The gap

### 1.1 What the example gets today

| session | answer |
|---|---|
| `with_split_segments`, the `legacy` opening as one `Moved` segment | refused: `SplitSegmentRefusal { segment: 0, reason: UnsupportedForm }` |
| `with_retained_openings(&[legacy opening], acme)` | builds, for another rule: the opening resolves to its top-level opening and `outer` is renamed. `f16` projects to `acme::legacy` |
| `with_split_segments`, `outer`'s opening cut around `namespace legacy { ... }` | builds: `outer::legacy` becomes `acme::legacy`, with `acme` at global scope |
| `RequalSession::new` with `rename_ns: [(legacy, [outer, acme])]` | certifies `outer::acme::f16` and `::outer::acme::f16` at both sites and refuses both as written |

So a whole nested rename has an answer in the `rename_ns` family, with
full-path spellings only. That family has no segments, no added
using-directives, no projected owners (`projected_ref_owner` answers the
original namespace), and none of the rules K-1, K-2, E, D, S, O, M and H.
Downstream refactoring tooling drives the split family for the top-level
rule and needs the same session for the nested one.

### 1.2 Where the top level is assumed

In `kiln_ast` (`ns_lookup_split.rs`) the projection is generic over
`parent()`, `inline_set`, `direct`, `edges`, `decl_scope`, `site_scope` and
`resolve_split_nomination`. Six places name the translation unit:

- `with_segments` and `resolve_opening_raw_segments`: an opening is a root
  opening when its lexical parent is the translation unit;
- `collect_explicit_segments` / `outer_namespace_def`: the root of a
  segment is its outermost enclosing opening;
- `ensure_destination`: the destination chain is built down from the
  translation unit and its first entry has parent `Real(tu)`;
- `own`: the destination root is found as a member of the translation unit
  only, by `ns == Real(tu)`;
- `projected_namespace_owner`: "the moved root has no owner" is tested by
  the destination's parent being the translation unit;
- `record_opening_plan`: a cut reopens every enclosing opening up to the
  translation unit.

In the driver (`requal/split.rs`): `outer_opening` in
`validate_edited_openings` and `collect_and_propagate_segments`; the root
test in the header loop and in `build_effective_segments`;
`validate_new_root` (`lookup_local(tu, new_root)`); `validate_reopen_chain`
(the chain of written names runs up to the translation unit and its first
name is replaced).

Spellings: `check_namespace_spelling_impl` and K-1's
`renamed_directive_spelling` write `lookup.path(target)`, the path from the
global namespace. The check that follows resolves whatever path it is given
by lookup at the site and compares the namespace found with the target
(`check_target_namespace`); it does not use that the path is the full one.

## 2. Rules of more than one segment

### 2.1 What a rule means

A rule is a pair of paths of identifiers, `from = f1::...::fN` and
`to = t1::...::tM`, both read from the global namespace. `from` is resolved
in the finished unit one component at a time, each as a member of the
namespace found so far or of its inline namespace set; using-directives are
not followed. Each component must find one namespace. A component that
finds a namespace alias, nothing, or namespaces of two different inline
sets refuses the rule. The namespace of the last component is `F`.

The rule is about entities. An inline namespace on the way that the path
does not write is still on the way: with `inline namespace v1` in `outer`,
`outer::legacy` and `outer::v1::legacy` are the same rule.

### 2.2 Shapes

| shape | example | decision |
|---|---|---|
| last component differs | `outer::legacy` to `outer::acme` | **supported.** Root `R = F`, new name `tN`. Every opening of `R` is one whole `Moved` segment. |
| one earlier component differs | `top::a::legacy` to `top::b::legacy` | **supported.** Root `R` = the namespace of `f1::...::fi`, new name `ti`. The openings of `F` are the `Moved` text; `R` and the namespaces between `R` and `F` are divided. |
| one segment | `legacy` to `acme` | today's rule: the first row with `E` the global namespace. |
| same paths | `a::b` to `a::b` | refused: there is no edit. |
| more components (`a::x` to `a::y::x`) | a wrap | refused here. The destination no longer mirrors the tree below the root: it needs a namespace that holds only the path, written as an added brace pair or, from C++17, as a nested header, and the moved text gets one more enclosing scope. `rename_ns` certifies this rule for a whole namespace today, with full paths (section 8.3). |
| fewer components (`a::y::x` to `a::x`) | an unwrap | refused. The moved text loses the enclosing scope `a::y`: every unqualified name that scope supplied changes meaning. That is a move of declarations into another namespace (the placement family), not a rename. `rename_ns` refuses it as well. |
| two components differ | `a::legacy` to `b::acme` | refused: these are two renames with two roots. Apply the rule for the outer component, then the rule for the inner one to the edited source. |
| the destination exists | `a::legacy` to `b::legacy` with a namespace `b` declared | refused by rule F (`QualifierUnstable`). The moved text would join `b`'s members, its using-directives and, for a later reader, its inline set; that is a merge, which `rename_ns` models for a whole namespace and `with_placements` for single declarations. |
| the root is inline or unnamed | | refused (`UnsupportedForm`), section 5. |

Why exactly one component: for a declaration in moved text, the chain of
enclosing namespaces is `..., R, E, ..., global` before the edit and
`..., n, E, ..., global` after it. Only the one level changes its name; no
scope is added, removed or replaced. Every unqualified lookup from moved
text therefore visits the same scopes in the same order, and the only names
whose lookup can change are the ones section 3.3 lists. No other shape has
this property.

### 2.3 From a rule to a plan

`rename_rule_plan(ast, sm, from, to)` resolves the rule as in 2.1,
classifies it as in 2.2 and returns the root, the new name, the edited
openings and the segments, or a `RenameRuleRefusal` (`Identity`,
`DepthChanges`, `SeveralComponents`, `NotANamespace(i)`,
`AliasComponent(i)`, `Ambiguous(i)`). It reads only the declaration tables,
so it costs no lookup and no session.

For the first supported shape the segments are one whole `Moved` segment
per opening of `R`. For the second, each opening `O` of `F` moves as text:

- if the brace group of `O` (the openings that share its braces,
  `NamespaceDef::first_decl`) starts at an opening of `R`, the segment is
  the whole opening, `Moved`: `namespace a::legacy {` becomes
  `namespace b::legacy {`;
- otherwise the opening `G` that holds `O`'s brace group as a member is cut
  at the two ends of that member's full extent: `Retained`, `Moved`,
  `Retained`. Adjacent members that both move share one `Moved` segment.

A client that builds plans itself (to move only some members) passes the
root and its own segments to the constructor and does not need this
function.

## 3. The projection (rule R)

### 3.1 The rule

Let `R` be a named namespace that is not inline, `E` the namespace it is a
member of (`E` may be the global namespace, a named, an inline or an
unnamed namespace), and `n` an identifier. A *root opening* is a lexical
opening of `R`: a namespace-definition of its own, or the component that
names `R` in a nested-namespace-definition.

**Rule R.** The edited program `T'` of a plan with root `R` and name `n`
has a namespace `E::n`, declared by each root opening whose first segment
is `Moved` and by each reopening that a cut writes for a `Moved` segment.
Its members are the declarations of the `Moved` segments, at the positions
and in the order they have in `T`. Below it, each namespace of the tree
below `R` that has a `Moved` part has a destination of the same name and
the same inline-ness. `R` keeps the `Retained` segments. Nothing outside
the root openings changes its namespace.

In the projection this is `DestinationNamespace { original: R, parent:
Real(E), name: n }` for the destination root `New(0)`. Three facts replace
the three uses of the translation unit:

- **Member of `E`.** `New(0)` is found as a member of `E` from its first
  opening on, wherever a member of `E` is found: by qualified lookup in
  `E`, through the inline namespace sets that `E` belongs to, through a
  using-directive that nominates `E`, and by unqualified lookup that
  reaches `E`. In `own` the hook runs for each holder of the inline set it
  walks, not for the queried namespace only.
- **Parent `E`.** Unqualified lookup that leaves `New(0)` continues in
  `E`, as it did when it left `R`. `parent()` already reads the
  destination's `parent` field; so do the common-ancestor computations of
  `[namespace.udir]/2` in `edges`.
- **Root openings by entity.** An opening is a root opening when its
  namespace is `R`. Its lexical parent must be an opening of `E` itself
  (section 5), and a cut's reopen chain ends at the root opening.

With `E` the global namespace this is the projection of today.

### 3.2 The new name (rule F)

**Rule F.** `n` is an identifier, not a keyword or an alternative token in
the unit's dialect, and names no declaration in `E` or in a member of
`E`'s inline namespace set at the end of the unit
(`Ast::lookup_local(E, n)` is empty; it includes the entries held for
inline members). Otherwise the session refuses with `QualifierUnstable`
(`UnsupportedForm` for a name that is not an identifier), as today for the
global namespace.

The search is the one `[namespace.def]` makes for the identifier of a
namespace-definition: the namespace it appears in and that namespace's
inline namespace set. If it finds a namespace, `namespace acme {` in `E`
reopens it; clang 19, clang 22 and GCC all accept

```cpp
namespace outer { inline namespace v1 { namespace acme { int other(); } }
                  namespace acme { int f16(); } }     // declares outer::v1::acme::f16
```

If it finds anything else the definition is ill-formed. Both are a merge or
an error, not a new namespace.

A declaration of `n` in any other namespace does not refuse the session. It
can change what a name means only at sites that can see both, and the row
queries of those sites decide (section 4.3).

### 3.3 What can change, and why nothing else does

For a root that is renamed whole, `T'` differs from `T` in the name of one
namespace. The lookups whose answer can differ are those that

1. named `R` by its old name `r`: `r` is gone from `E`, so the name is not
   found, or finds a namespace `r` of an enclosing scope that `R` used to
   hide. The second case compiles (section 4.3, last row);
2. look up `n` after the first root opening at a site that reaches `E`:
   they now find `E::n`, alone or together with another `n`.

For a divided root there are in addition the lookups between the two
parts, which are the subject of the split projection at any depth:
retained text no longer finds moved members without a qualifier or a
directive, and the reverse.

Everything else is unchanged because the scope chain of every site is
unchanged (section 2.2) and no declaration changes its position or its
enclosing scopes other than `R` to `n`. This is the non-interference
argument of the top-level projection; it never used that `E` is global.

## 4. Spellings (rule W)

### 4.1 Inside and outside the enclosing namespace

`respell_admissible` and `respell_admissible_projected` return
`lookup.path(target)`: the path from the global namespace. For the example
that is `outer::acme` at every site: correct, and longer than what was
written inside `outer`. The spellings a rename wants are relative to the
site:

| site | written | certified (prototype) | refused |
|---|---|---|---|
| in `outer` | `legacy::f16` | `acme::f16`, `outer::acme::f16`, `::outer::acme::f16` | as written |
| at global scope | `outer::legacy::f16` | `outer::acme::f16`, `::outer::acme::f16` | as written; `acme::f16` (clang: undeclared identifier `acme`) |

### 4.2 The query

```rust
pub fn respell_admissible_written(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    written: &[Symbol],
    rooted: bool,
) -> Result<(), RequalReason>;

/// The target `respell_admissible_projected` uses for `row`.
pub fn projected_respell_target(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
) -> Result<NsRef, RequalReason>;
```

**Rule W.** Replacing the first `replaced` qualifier components of `row`
with `written` (after `::` when `rooted`) is certified when the checks of
`respell_admissible` pass with `written` in the place of the target's path:

- W1. each component is an identifier that is not a macro at the site, and
  the token boundaries of the edit hold;
- W2. in the projection, at the site and for each scope the site can be
  read in, `written` names `target`: the first component is looked up as
  the first name of a nested-name-specifier (unqualified, or in the global
  namespace when `rooted`), each later one in the namespace found so far,
  with aliases, inline sets and using-directives as the projection has
  them;
- W3. the name after the kept components finds the projection of the set
  it found in `T`, with the same ownership for a declarative row;
- W4. in a position that is mangled, the qualifier does not change at all
  (the existing `DependentName` refusal compares the edited qualifier with
  the written one, whatever the source of the components).

W2 and W3 are `check_target_namespace` and the found-set comparison of
`check_namespace_spelling_impl`. They are what makes the full path sound
today; the full path is one input they accept. `AddedUsingDirective::
written` is already a spelling proposed by the caller and certified
against a target in the same way.

The query answers in any session, also one built by `RequalSession::new`.
`replaced == 0` inserts the components before an unqualified name, as
`requal_admissible` does with the full path.

What the caller proposes is not kiln's concern, and no proposal needs
knowledge of lookup. A useful order:

1. the spelling as written (`replaced = 0`, the translation unit as
   target), which certifies for every name the rename does not touch;
2. the written qualifier with one token changed: the component whose `Nns`
   row has the root as its entity, replaced by `n`. This keeps the depth
   the author chose, a written alias before it, and an omitted inline
   namespace;
3. the full path, `respell_admissible_projected(.., false)`;
4. the full path after `::`.

### 4.3 Collisions

The session refuses only for rule F. Every other `acme` is decided where it
is seen. Prototype answers, with what clang 19 and 22 do with the edited
source:

| unit | site | answer | clang on the edit |
|---|---|---|---|
| `outer::acme` exists; or `acme` in an inline member of `outer`; or `int acme;` in `outer` | | session refused, `QualifierUnstable` | reopens the inline member's `acme`, or redefinition |
| `::acme` exists; `outer` uses `acme::f16` before the root opening | that use | as written certifies | still calls `::acme::f16` |
| the same use after the root opening | that use | as written refused; `::acme::f16` certifies | as written compiles and calls `outer::acme::f16` |
| `outer::inner::acme` exists; `inner` uses `legacy::f16` | that use | `acme::f16` refused; `outer::acme::f16` certifies | `acme::f16` compiles and calls `outer::inner::acme::f16` |
| `outer::acme` exists and the root is `outer::v1::legacy`, `v1` inline | uses in `outer` | `acme::f16` and `outer::acme::f16` refused; `outer::v1::acme::f16` certifies. A use of the old `outer::acme` after the root opening has no certified spelling | "reference to 'acme' is ambiguous" |
| `::legacy` exists besides `outer::legacy` | `legacy::f16` in `outer` | as written refused; `acme::f16` certifies | as written compiles and calls `::legacy::f16` |
| `::acme` exists and the root is in an unnamed namespace | `legacy::f16` at global scope | `acme::f16` and `::acme::f16` refused | ambiguous |

Three of these edits compile with another meaning. They are the reason the
as-written check runs on every row and not only on rows that name the root.

The fifth row is a plan the client should not write: after it, the old
`outer::acme` cannot be named from where both are visible. The session
still builds, because the units that do not look at `outer::acme` after the
root opening are unaffected and the refusals name exactly the rows that
are. The alternative, refusing the session whenever `n` is declared in a
namespace of `E`'s enclosing namespace set, is a stricter rule F and can be
adopted later without changing any certified answer.

## 5. Inline and unnamed namespaces

| where | example | decision |
|---|---|---|
| `E` is inline, or an inline namespace lies above `E` | root `outer::v1::legacy`, `v1` inline | **supported.** `acme` is found from `outer` through the inline set. A spelling that omitted `v1` keeps omitting it by rule W (`outer::legacy::f16` to `outer::acme::f16`); the full path is `outer::v1::acme`. |
| `n` is declared in `E`'s inline namespace set | | session refused (rule F). |
| `n` is declared in a namespace that has `E` in its inline namespace set | `outer::acme` with root in `outer::v1` | session builds; rows that see both refuse (section 4.3). |
| the root is inline | `outer::legacy` with `inline namespace legacy` | **refused**, `UnsupportedForm`, as at the top level today. Members of an inline root are members of `E` for every lookup that does not name the root, so the rename changes no such lookup and changes the mangled name of every member; a divided inline root would put two inline namespaces with colliding members into `E`. Renaming a whole inline namespace (a version step) is a rule of its own. |
| inline below the root | `outer::legacy::v2` inline | unchanged: the destination mirrors it (`check_inline_consistency`). |
| a root opening written in a namespace other than `E` | `namespace outer { inline namespace v1 { namespace legacy {} } namespace legacy {} }`: the second opening reopens `outer::v1::legacy` from `outer` | **refused**, `NoEvidence`, naming the opening. `namespace acme {` at that place would declare `outer::acme`, not `outer::v1::acme`. The check exists (`primary_context(lexical) != semantic_namespace(def)`). |
| the `to` side asks for another inline-ness | | not expressible: the destination root is not inline because the root is not. |
| an unnamed namespace above the root | root `legacy` in `namespace { }` | **supported.** There is no path from the global namespace, so `respell_admissible` answers `UnsupportedForm` as today and rule W carries every spelling (`acme::f16`). `lookup.tail_path` gives the components up to the unnamed namespace. |
| the root is unnamed | | **refused**, `UnsupportedForm`: no token carries its name. |

`AddedUsingDirective::target` is a path from the global namespace. A
directive that nominates a destination below an unnamed namespace cannot be
described; such a plan has no added directive for those namespaces.

## 6. Openings

### 6.1 The header

The name of a root opening is one identifier token, in every form:

| root opening of `outer::legacy` | edit when its first segment is `Moved` |
|---|---|
| `namespace outer { namespace legacy {` | `legacy` to `acme` |
| `namespace outer::legacy {` | the second component |
| `namespace outer::legacy::detail {` | the middle component; `detail` moves with it |
| `namespace outer::inline v1::legacy {` (C++20) | the last component |

Each component of a nested-namespace-definition has its own
`NamespaceDef` with its own name span, so `validate_renamed_root_header`
checks the token of the component that is the root opening, as it checks
the top-level one today (one identifier token that spells the old name; the
new name is not a macro there).

### 6.2 Cuts

A cut closes and reopens the brace groups of the chain from the root
opening down to the innermost opening at the cut. The namespaces above the
root are not part of the plan. They are still part of the text when the
root opening shares its braces with them:

| root opening | written at a cut where a `Moved` segment starts |
|---|---|
| `namespace outer { namespace legacy {` | `} namespace acme {` |
| `namespace outer::legacy {` | `} namespace outer::acme {` |
| `namespace outer::legacy::detail {`, cut in `detail` | `} namespace outer::acme::detail {` |

This is rule M's text of WP-5162, read with this design's root: one `}` and
one `namespace <names> {` per brace group, the names of a group being the
names of all openings that share its brace, with the root's replaced by the
root name of the side that starts. Closing and reopening a component above
the root changes no lookup: a namespace is one scope over all its
definitions, and its using-directives and declarations do not belong to an
opening. The projection therefore records no reopening for it. The text
checks do apply to it: `validate_reopen_chain` walks on above the root
through the components of the root opening's brace group, refuses an inline
or attributed one and a name that is a macro at the cut, as it does for the
openings of the chain.

The nested stack invariant, the no-straddle rule and child alignment are
stated between an opening and its lexical parent inside the root, and do
not change. The prototype certifies a cut in `namespace outer { namespace
legacy { keep | move } }` (`acme::move`, `legacy::keep` as written) and in
`namespace outer::legacy { keep | move }`, and clang accepts both edits.

### 6.3 Openings held by a macro

Rules M and H of WP-5162 are stated on the root opening, its brace groups
and its name token. They apply with a root below the top level:

- rule O: a refusal about an opening names that opening; the fallback
  "the root opening of the first segment" uses the plan's root;
- rule M: the names of a group come from the declarations, so the
  components above the root are written from their declarations too;
- rule H: the site `W` is the token that spells the root's name. For
  `#define OPEN namespace outer::legacy {` that is the `legacy` token of
  the replacement list. H3 asks of each delivered copy "is this the name of
  a root opening whose first segment is `Moved`", which is a question about
  the plan's root openings at any depth.

Without those rules a root header delivered by a macro refuses, with
`InsideMacroInvocation`, the opening and the location (prototype). An
opening the plan leaves out stays `Retained` as today.

## 7. Names of the renamed namespace

### 7.1 Using-directives

K-1 (a directive whose nominee is renamed whole keeps nominating it; the
client respells its row) and K-2 (a directive whose nominee is divided
keeps nominating the retained part) are stated on the namespaces of the
projected tree. With rule W the whole nomination has the short forms:

| directive | certified (prototype) | refused |
|---|---|---|
| `using namespace legacy;` in `outer::user` | `acme`, `outer::acme` | as written |
| `using namespace outer::legacy;` at global scope | `outer::acme` | `acme` |

and an unqualified name found through either directive certifies as
written.

One change. The projection keeps a renamed directive only while "some
respelling of it certifies" (the dangling test of WP-5136), and the
candidates are the full path with and without `::`. A nominee below the top
level also has the spellings that start at an enclosing namespace of the
directive; under an unnamed namespace it has only those. The test adds each
proper tail of `lookup.tail_path(nominee)`. A directive that the client
respells in another certified way is still consistent with the projection:
every certified respelling nominates the same namespace.

**WP-5160.** Lemma P (the pairing of the two parts of a divided nominee)
requires that both roots are members of one namespace. Rule R makes that an
invariant: `R` and `E::n` are members of `E`. The case that design leaves
open, roots in different namespaces (`--from x::legacy --to acme`), is a
change of depth and is refused in section 2.2, so K-2 needs no extension.
The alias arm of rule A and K-2's arm are added to the same function
(`resolve_written_target`); their order is: the text finds the namespace;
else renamed whole (K-1, rule A); else divided (K-2, directives only).

### 7.2 Namespace aliases (rule A)

Today "namespace aliases keep resolving by their text". After a whole
rename the text of `namespace L = outer::legacy;` finds nothing, the alias
is unanswerable, and

- its own row has no respelling: `UnsupportedForm` with the destination as
  target, `QualifierUnstable` from `respell_admissible_projected`;
- every name through it (`L::f16`) refuses as written with `NoEvidence`.

This is so at the top level as well (`namespace L = legacy;` under
`with_retained_openings`). The alias is the most common way such code
names the namespace, so a whole rename needs it.

**Rule A.** A namespace alias written in file text whose namespace the plan
renames whole designates the renamed namespace in the projection, provided
some respelling of its row certifies (the full path, the full path after
`::`, or a proper tail); otherwise it dangles and resolves by its text. The
client respells the row: the whole name after `=` is replaced
(`replaced` = qualifier components + 1) and the target is the renamed
namespace, which `respell_admissible_projected` and
`projected_respell_target` supply as they do for a directive.

An alias of a divided namespace keeps resolving by its text and designates
the retained part, as WP-5160 decides. Names of moved members through it
refuse as written and are respelled.

Prototype: `namespace L1 = legacy;` in `outer` certifies `acme`;
`namespace L = outer::legacy;` certifies `outer::acme`; `L1::f16` and
`L::f16` certify as written; the top-level case certifies likewise.

The implementation is K-1's: the arm in `resolve_written_target` without
its `!alias` condition; `split_directive_*` accepting an alias declaration;
the candidates of the dangling test extended by the `NamespaceAlias` rows
of renamed namespaces (an index beside `using_directive_rows`); and
`renamed_directive` in the driver accepting a `NamespaceAlias` row.

### 7.3 Using-declarations

`using legacy::f16;` and `using outer::legacy::f16;` have a `UsingDecl` row
with a namespace qualifier. They respell as any qualified name: `acme` in
`outer`, `outer::acme` at global scope (prototype). The declaration keeps
naming the same entity, so names found through it certify as written.

### 7.4 Declarator-ids

A definition written outside the root openings, `int outer::legacy::f16()
{}` at global scope or `int legacy::f17() {}` in `outer`, names the root in
a declarator-id (a `Redecl` row).

A split session answers the declarator queries for a declaration that stays:
its contract is that "an earlier owning declaration must remain in the
retained namespace". For a member that moves it refuses
(`QualifierUnstable`), at the top level today and for a nested root in the
prototype, with every spelling. The top-level rename certifies those
declarators with the three in-place declarator queries
(`respell_out_of_line_in_place`, `respell_namespace_declarator_in_place`,
`respell_member_declarator_in_place`), which take a session without a plan,
the renamed openings and the new root name, and check the declarator, its
return type and its forms in a projection of their own (`OpeningLookup`).
They resolve each opening to its outermost opening and replace the first
component of the owner's path: given the nested `legacy` opening and `acme`
they answer `acme::legacy` for both definitions above, which is the rule
`outer` to `acme`.

**Decision.** The declarator-id of a moved member written outside the root
openings is certified by that family, and the family takes the root: each
query gets a form with `root: DeclId` in which

- the selected openings are root openings by entity (`selected_openings`),
  under rule F for the new name and with the lexical-parent condition of
  section 5;
- the certified path is the owner's path with the root's component
  replaced, and the caller may propose a shorter one (`acme` for
  `int legacy::f17() {}` in `outer`) under rule W;
- `OpeningLookup` finds the destination as a member of `E`.

The existing forms are the new ones with the outermost namespace as root.
This is a step of its own (section 9.1, step 6), because it touches a
second projection. Until it lands, a plan with such a definition has no
certified edit for that declarator, and the client sees it: the `Redecl`
row refuses.

The site of such a definition stays valid for every supported rule:
`[dcl.meaning]` requires it in a namespace that encloses the member's
namespace, every namespace that encloses `R` and is not `R` encloses `E`,
and `E::n` is a member of `E`. Only a definition written inside a retained
part of a divided root for a member of a moved namespace below it loses
its enclosure; it refuses, as at the top level.

Members defined inside the root openings (`namespace outer::legacy { int
S::m() {} }`), the usual form, name no part of the path and need no edit.

## 8. Reuse and composition

### 8.1 What changes where

| component | today | with a root |
|---|---|---|
| `OpeningSplit::with_segments` | root = outermost namespace of the segments | `root: Option<DeclId>`; an opening is a root opening by its entity |
| `collect_explicit_segments` | `outer_namespace_def` | `root_namespace_def(def, root)` |
| `ensure_destination` | chain from the translation unit, parent `Real(tu)` | chain from the root opening, parent `Real(E)` |
| `own` | hook when the queried namespace is the translation unit | hook for each holder that is the destination's parent |
| `projected_namespace_owner` | root by parent == translation unit | root by entity |
| `record_opening_plan` | reopen chain to the translation unit | ends at the root opening |
| `NamespaceLookupAt::with_split_segments` | | wrapper of `with_rooted_split_segments(root, ..)` |
| `build_split_session` | `outer_opening` | `root_opening(opening, root)`; `root` threaded through the validators |
| `validate_new_root` | `lookup_local(tu, n)` | `lookup_local(E, n)` |
| `validate_reopen_chain` | names from the top-level opening | from the root opening, plus the components above it in its brace group |
| `check_namespace_spelling_impl`, `renamed_directive_spelling` | `lookup.path(target)` | the proposal when one is given |
| dangling test | full path, rooted or not | plus proper tails; plus alias rows |
| `resolve_written_target` | K-1 for directives | and for aliases |

Nothing else in the projection or in the row queries changes. `direct`,
`edges`, `inline_set`, `decl_scope`, `site_scope`, the segment tiling, the
added-directive checks, `projected_owner` and `projected_ref_owner` are
used as they are.

### 8.2 The sibling designs

- **WP-5160 (K-2).** Section 7.1: Lemma P's precondition is rule R's
  invariant; the arms share `resolve_written_target`.
  `respelled_directives()` lists the directives the client must respell;
  the aliases of rule A belong in the same list (or a sibling
  `respelled_aliases()`), since the client has to edit them for the
  session's answers to hold.
- **WP-5162 (E, D, S).** Stated on declarations and rows; a root below the
  top level changes none of them. `unplaced_members()` is unchanged.
- **WP-5162 (O, M, H).** Section 6.3. `renamed_headers()` and
  `header_site()` enumerate root openings whose first segment is `Moved`;
  with a nested root the header token is the component's name span.
- **Shared code.** Both designs change `build_split_session` (the rebuild
  loop, the refusal mapping). This design adds one parameter to it and to
  the validators it calls; the overlap is the signature.

### 8.3 The `rename_ns` family

`RequalSession::new` with `rename_ns` stays as it is. For a whole rename
with the same parent both families now answer, and for every row the two
must give the same answer to the same question: the full path, rooted or
not, certifies in one exactly when it certifies in the other. The example
agrees (`outer::acme` at both sites, as written refused). This is a
differential test over the corpus of section 9.2, and the cheapest check
that the generalized projection did not drift.

`rename_ns` keeps two of the rules this design refuses, for a whole
namespace: a rename that adds a level (`outer::legacy` to
`outer::wrap::legacy` certifies `outer::wrap::legacy::f16` at both sites of
the example) and a merge into an existing namespace. It requires the new
path to keep the old path's parent as a prefix, so a change of parent
(`other::legacy`) and an unwrap (`legacy`) are invalid there too, and every
row of such a session answers `NoEvidence`.

## 9. Plan

### 9.1 Steps

1. **Projection root (`kiln_ast`).** `OpeningSplit::with_segments(root:
   Option<DeclId>, ..)`, the `root` field, `root_namespace_def`, the
   destination parent, the `own` hook per holder, the root test in
   `projected_namespace_owner`, the end of the reopen chain.
   `NamespaceLookupAt::with_rooted_split_segments`; `with_split_segments`
   delegates with `None`. No behaviour change for a top-level root: the
   existing suites are the test.
2. **Session (`kiln_driver`).** `RequalSession::
   with_nested_split_segments`; `root_opening`; `root` through
   `validate_edited_openings`, `collect_and_propagate_segments`,
   `build_effective_segments`, the header loop; rule F in
   `validate_new_root`; the components above the root in
   `validate_reopen_chain`. The refusal for a root that is not a namespace,
   is unnamed or is inline is `UnsupportedForm` naming the root.
3. **Rule W.** `respell_admissible_written`, `projected_respell_target`,
   `NamespaceLookupAt::tail_path`. The proposal is an argument of the
   spelling check, not session state: it is threaded through
   `check_spelling`, `check_row_spelling`, `check_namespace_spelling_impl`
   and `renamed_directive_spelling`, and it is part of the key of the
   macro-landing certificate (`landing::certificate` builds and caches by
   `(site, replaced, target, rooted, declarative)` and reads the target's
   path itself) so that a name written by a macro is certified for the
   proposed components. The prototype keeps the proposal in a cell and
   refuses such names with `InsideMacroInvocation`.
4. **Dangling test and rule A.** Tails in
   `uncertifiable_renamed_directives`; the alias arm, the alias rows index,
   `renamed_directive` for `NamespaceAlias` rows; the alias list beside
   `respelled_directives()` once WP-5160 has landed.
5. **`rename_rule_plan`** and `RenameRuleRefusal` (section 2.3).
6. **Declarator queries with a root** (section 7.4): `root` forms of the
   three in-place declarator queries; `selected_openings`,
   `NamespaceDefinition::new`, `verify_owner_path`, `verify_fresh_root` and
   `OpeningLookup` by the root's entity and `E`; the existing forms
   delegate.
7. **Spec and API documentation** (section 9.3); `with_retained_openings`
   and the in-place declarator queries document that a nested opening
   selects its top-level opening and point to the root forms.
8. **Tests** (section 9.2), each for the baselines 19 and 22.
9. **After WP-5162 lands:** the macro rows of the matrix (rules M and H
   with a nested root). **After WP-5160 lands:** the K-2 rows.

Steps 1 and 2 are one change. Steps 3 and 4 are independent of them and of
each other and are useful at the top level alone. Step 5 depends on 2.
Step 6 depends on nothing but rule R's definitions and on step 3 for the
short forms.

### 9.2 Test matrix

Each row is a unit, the plan, the queries with their answers, and the
edited source compiled by clang 19 and clang 22: a certified edit compiles
and runs to the same result; a refused twin is rejected by clang or runs to
the other result. Rows marked P exist in the prototype's test module.

| area | certified | refused twin |
|---|---|---|
| the example (P) | `acme::f16` in `outer`; `outer::acme::f16`, `::outer::acme::f16` outside | as written at both sites; `acme::f16` outside |
| rule F (P) | | `outer::acme` exists; `acme` in an inline member of `outer`; `int acme;` in `outer` |
| `::acme` (P) | use before the root opening as written; after it `::acme::f16` | after it as written (runs to the other result) |
| nearer `acme` (P) | `outer::acme::f16` in `inner` | `acme::f16` there (other result) |
| uncovered `::legacy` (P) | `acme::f16` | as written (other result) |
| inline above (P) | `acme` in `outer`; `outer::acme` and `outer::v1::acme` outside | |
| `outer::acme` beside root in inline `v1` (P) | `outer::v1::acme::f16` | `acme::f16`, `outer::acme::f16`; the old `outer::acme` after the opening |
| inline root (P) | | session, `UnsupportedForm` |
| opening through an omitted inline parent (P) | | session, `NoEvidence` |
| unnamed above (P) | `acme::f16` inside and at global scope | the full path, `UnsupportedForm`; with `::acme` present, `acme::f16` |
| unnamed root | | session, `UnsupportedForm` |
| header forms (P) | `namespace outer::legacy {`, `namespace outer { namespace legacy {`, `namespace outer::legacy::detail {` in one unit | |
| header from a macro (P) | after WP-5162: rule H at the `legacy` token | today: session, `InsideMacroInvocation` |
| cut in a nested root (P) | `acme::move`; `legacy::keep` as written | `legacy::move` as written; unqualified `keep` from moved text |
| cut in a shared brace group (P) | `} namespace outer::acme {` | inline or attributed component above the root |
| cut in a macro-held nested opening | after WP-5162: rule M with the components above the root | |
| earlier component (P) | `top::a::legacy` to `top::b::legacy`: `b::legacy::f`, `top::b::legacy::f`; `a::keep` as written | `a::legacy::f` as written |
| added directive (P) | `using namespace acme;` at the start of the retained part of `outer::legacy` | the same directive with `acme` hidden by a nearer one |
| directives (P) | `using namespace legacy;` to `acme` / `outer::acme`; names through it as written | as written; `acme` from outside `outer` |
| K-2 with a nested root | after WP-5160: a directive nominating a divided `outer::legacy` | |
| aliases (P) | `namespace L1 = legacy;` to `acme`; `L = outer::legacy` to `outer::acme`; `L::f16` as written; the top-level case | an alias with no certifiable respelling dangles: names through it refuse |
| using-declarations (P) | `using legacy::f16;` to `acme`; `using outer::legacy::f16;` to `outer::acme` | |
| declarator-ids (step 6) | `int outer::legacy::f16() {}` to `outer::acme`; `int legacy::f17() {}` in `outer` to `acme`; `int outer::legacy::S::m() {}` | before step 6 (P): the `Redecl` rows refuse in the split session, `QualifierUnstable`; a definition in a retained part of a divided root for a member of a moved namespace below it |
| rule W in other sessions | a proposal in a `RequalSession::new` session; `replaced == 0` insertion | a component that is a macro at the site; a mangled position |
| `rename_rule_plan` | the two supported shapes, with and without an unwritten inline namespace | each `RenameRuleRefusal` |
| differential | split session and `rename_ns` session agree on full-path answers for every row of the units above with a whole rename | |
| unchanged | the existing requalification suites pass without edits | |

### 9.3 Spec text

In `spec/ast.md`, after "In-place wrap segments within a namespace split
(WP-4710)":

> ###### Renaming a namespace below the top level (WP-5164)
>
> `RequalSession::with_nested_split_segments(ast, sm, pp, root,
> edited_openings, segments, new_name, added)` is `with_split_segments`
> with the renamed namespace named by the caller. `root` is an opening of
> a named namespace `R` that is not inline, at any depth, and `E` is the
> namespace `R` is a member of. A *root opening* is a lexical opening of
> `R`, including the component that names `R` in a
> nested-namespace-definition. The destination root is a namespace named
> `new_name` and a member of `E`; it is declared by each root opening whose
> first segment is `Moved` and is found from then on wherever a member of
> `E` is found. Destinations below it mirror the namespaces below `R`.
> `with_split_segments` and `with_retained_openings` are this constructor
> with `R` the outermost namespace of the openings: in the text above,
> "top-level opening" reads "root opening" and "old root" reads `R`.
>
> Construction refuses when `root` is not a namespace, or `R` is unnamed
> or inline (`UnsupportedForm`); when `new_name` is not an identifier of
> the dialect (`UnsupportedForm`) or names a declaration in `E` or in a
> member of `E`'s inline namespace set at the end of the unit
> (`QualifierUnstable`); and when a root opening's lexical parent is not an
> opening of `E` (`NoEvidence`, naming the opening).
>
> The name of a root opening is the one identifier token of its own
> component. A close/reopen at a boundary closes and reopens the brace
> groups from the group of the root opening down to the innermost opening
> that contains the boundary. A component above the root that shares the
> root opening's brace group is written again with its own name
> (`} namespace outer::acme {` for `namespace outer::legacy {`); it is
> subject to the reopen-chain checks and the projection records no
> reopening for it.
>
> A plan can express a rule `from` to `to` whose paths have the same length
> and differ in one component: the namespace of that component is `R`. When
> it is the last component every opening of `R` is one whole `Moved`
> segment; otherwise the openings of the `from` namespace are the `Moved`
> text. `rename_rule_plan(ast, sm, from, to)` returns the root, the new
> name and the segments, or a `RenameRuleRefusal`: `Identity`,
> `DepthChanges`, `SeveralComponents`, `NotANamespace(i)`,
> `AliasComponent(i)`, `Ambiguous(i)`.
>
> ###### Spellings proposed by the caller (WP-5164)
>
> `respell_admissible_written(session, row, replaced, target, written,
> rooted)` checks replacing the first `replaced` named qualifier components
> of `row` with the components `written`, after `::` when `rooted`. It
> applies every check of `respell_admissible` with `written` in the place
> of the target's path: the components must name `target` by the lookup of
> a nested-name-specifier at the site in the edited program (through
> aliases, inline namespace sets and using-directives), and the name must
> keep its found set and ownership. An empty `written` is `UnsupportedForm`.
> `projected_respell_target(session, row, replaced)` returns the target
> that `respell_admissible_projected` uses. `NamespaceLookupAt::tail_path`
> returns the named namespaces from a target up to the translation unit or
> to the first unnamed namespace on the way.

Replace, in "Retained openings" (the K-1 paragraph of WP-5136), "Namespace
aliases keep resolving by their text." with:

> A namespace alias written in file text whose namespace the split renames
> whole designates the renamed namespace, under the conditions of a renamed
> directive: some respelling of its row must certify, else it dangles and
> resolves by its text. An alias of a namespace the split divides keeps
> resolving by its text. The respellings tried for a directive or an alias
> are the nominee's path, that path after `::`, and each proper tail of
> `tail_path`.

and in the same paragraph state the whole-nomination target for a
`NamespaceAlias` row as for a `UsingDirective` row.

## 10. Limits and findings

### 10.1 Limits of this design

- **One renamed component per session.** Section 2.2.
- **No wrap, unwrap or merge** in the split family. `rename_ns` keeps the
  wrap and the merge of a whole namespace; an unwrap is a placement.
- **Inline root, unnamed root, root opening through an omitted inline
  parent**: refused (section 5).
- **`n` declared in a namespace that sees `E` through an inline set** is
  decided per row; such a plan can leave an existing namespace without a
  spelling (section 4.3).
- **Declarator-ids of moved members written outside the root openings**
  have no certified edit until step 6 (section 7.4). The split session
  refuses them at any depth, and the in-place declarator queries are
  top-level until then.
- **Added directives below an unnamed namespace** cannot be described
  (`AddedUsingDirective::target` is a path from the global namespace).
- **Rule W on a name written by a macro** needs step 3's key change; until
  then it refuses.

### 10.2 Findings outside this design

1. **`with_retained_openings` and a nested opening.** A nested opening
   resolves to its top-level opening, as documented. Given the `legacy`
   opening of the example and `acme`, the session certifies the rename of
   `outer`. A client that means the nested rule gets consistent answers
   about another program. The new constructor is the way to say it; the old
   one should say so in its documentation, or refuse a nested opening once
   clients have moved.
2. **The in-place declarator queries and a nested opening.** The same
   resolution: `respell_out_of_line_in_place` with the nested `legacy`
   opening and `acme` answers `acme::legacy` for
   `int outer::legacy::f16() {}`. Step 6 gives the nested rule its own
   form.
3. **Aliases of a renamed namespace refuse at the top level** (section
   7.2). Rule A fixes it there as well.
4. **An `Nns` row that names a destination namespace never certifies.**
   `found_key` maps a namespace found by a `Nested` lookup to
   `NsRef::Real` and drops `NsRef::New`, so the found set of the projection
   is "unknown" and the row answers `QualifierUnstable`: for `detail` in
   `detail::c()` inside a namespace that moves whole, and for `L` in
   `L::f16` under rule A, while the terminal rows of the same names
   certify. This is so at the top level today. A client certifies the
   terminal row. The fix is to compare namespaces modulo the projection
   (`Real(original)` with its destination when the namespace moved whole).

## 11. Open questions

1. **Who chooses the spelling.** Rule W certifies a proposal. A query that
   returns the shortest certified spelling, or the one-token rename of
   section 4.2 item 2, would save the client the candidate loop. It is not
   needed for soundness; it would fix a preference inside kiln that
   different clients may not share.
2. **A stricter rule F.** Refuse the session when `n` is declared in any
   namespace of `E`'s enclosing namespace set (section 4.3, fifth row)?
   The per-row answers are sound either way.
3. **Whole rename of an inline namespace.** The ABI version step
   (`inline namespace v1` to `v2`) is the valuable case and is not a split:
   no lookup changes except those that name it. It may deserve its own
   rule rather than an extension of rule R.
4. **Wrap in the split family.** From C++17 the edit of a wrap is one
   header token (`namespace x {` to `namespace y::x {`) and the added scope
   holds only the path. If downstream refactoring tooling needs segments or
   added directives for that rule, the destination needs one synthetic
   level above the mirrored tree; nothing else in the projection changes.
5. **`AddedUsingDirective::target` as a namespace reference** instead of
   a path, to reach destinations below an unnamed namespace.
6. **One projection for declarators.** Step 6 extends the second
   projection (`OpeningLookup`) beside the split projection. The
   alternative is that a split session answers the declarator of a moved
   member itself (ownership already follows the member: an out-of-line
   redeclaration creates no second owner) and the in-place declarator
   queries become views of it. That removes the parallel path at every
   depth; it changes the top-level contract ("an earlier owning declaration
   must remain in the retained namespace") and is larger than this
   package.
