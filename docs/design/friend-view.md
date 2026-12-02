# WP-4001 design note: friend binding under a counterfactual view

Read against kiln main b0b2e4930. Nothing was built. Five probes were run
with an existing debug build of b0b2e4930 (`-fkiln-dump-friend-bindings`,
`-fkiln-dump-friend-forms`) and one with clang++-19; they are marked **[probe]**. Everything
else is from reading `kiln_ast/src/ns_lookup.rs`, `kiln_ast/src/friend_form.rs`,
`kiln_sema/src/class/friend.rs`, `kiln_sema/src/decl.rs` and spec/ast.md §4.3.1, §23.7.

## 0. Verdict

- **Tier: split.** The view answers *lookup* (which declarations a friend can see on P′) and
  *type identity* (parameter-type-list equality on signatures `stable()` accepts). It never
  *ranks*: [temp.func.order], [temp.constr.order] and constraint satisfaction stay with the
  exact path (WP-3994). Two or more live template candidates: the list, not a winner.
- **Contract changes (§5), agreed by the client 12-02.** A friend binds at its own
  position, and the view has no position for added declarations: `Bound` carries
  `declared_before: Yes | Depends`, and `Found(list)` is a superset that also covers a
  non-dependent friend whose match the view did not rank.
- **The request's own repro is placement-dependent [probe].** Constrained `g` pasted before
  `acme::C`: `found [g@1, g@3]`, bound the constrained one. Pasted after `C` (same view,
  also a legal paste under the 3848 contract): `found [g@2]`, bound the unconstrained one.
  So "the constrained template" is not an answer any all-placements contract can give.
  `Found(both)`, which the client already listed as acceptable, is.
- **Stage 1** is function friends by parameter-type-list only (§7): no template matching.
  1a reuses `stable()`, `summary()`, `ConflictClass::Plain`; 1b narrows rule K (§3.2).

## 1. What kiln does today (the oracle the view must equal)

| friend form | kiln rule (§23.7) | where sema decides | lookup | matching |
|---|---|---|---|---|
| `friend R f(P);` unqualified function | `InnermostNamespace` | `declare_friend_impl` → `act_on_function`, branch `friend && d.qualifier.is_none()` (decl.rs ~5938) | `hidden_friend_redecl_set`: the exact namespace, hidden friends included, **not** inline namespaces, using-shadows dropped | `pick_prev_function`: correspondence; else introduces |
| `template<..> friend R f(P);` | `InnermostNamespace` | same | same | template-head + type equivalence |
| `friend R Q::f(P);` namespace qualifier | `Qualified` | same, branch `friend && !method && qualifier is namespace` | qualified lookup plus hidden friends of Q, inline set included (decl.rs ~3592, WP-3806) | correspondence, no introduction |
| `friend R g<>(P);`, `friend R Q::g<A>(P);` | `Ordinary` / `Qualified` | `declare_friend_spec` → `friend_spec_lookup` → `match_function_spec_in` | unqualified: `lookup_name_dn` (ordinary, from the class scope out); qualified: `lookup_in_dn` minus using-shadows | [temp.deduct.decl], partial ordering, constraints |
| `friend class D;` | `InnermostNamespace`, `InnermostNamespaceSubtree`, `EnclosingClass` | `act_on_friend_tag` → `lookup_friend_tag` | class scope, then the innermost namespace and its subtree (WP-4009) | tag kind; else introduces |
| `friend D;`, `friend class Q::D;`, `friend D<int>;` | `Ordinary` / `Qualified` | `declare_friend_type` | type-name lookup | none |
| `friend A::A();`, `friend void A::m();` | `Qualified` | `declare_special_member_friend`, `act_on_function` | members of A | type, cv, ref |
| friend of a templated class, unqualified function | deferred | `templ/subst/decls.rs` | at each instantiation | per specialization |
| local class | innermost non-class scope | `local_friend.rs` | block scope ([class.friend]/11) | |

Probe results that shape the design **[probe]**:
- P1. `struct A { friend void k(int); }; struct B { friend void N::k(int); };` binds
  `Qualified bound=N::k`: a qualified friend finds an entity only hidden friends declare.
  The qualified arms must read hidden entries (`View::summary`, not `View::own_set`).
- P2. With `inline namespace inl { void m(int); }`, `friend void m(int);` introduces `N::m`
  (exact scope), and a following `friend void N::m(int);` binds `N::inl::m`. Two
  corresponding entities in Q's inline set: the view refuses.
- P3. `friend void f(A);` after `void f(A);` after an earlier hidden friend: `bound` is the
  earlier friend (a chain head), so the view compares entities by chain, not by `bound`.
- P4. `namespace N { void u(int); template<class U> void u(U); struct F { friend void
  N::u(char); }; }`: kiln rejects ("does not match any declaration"), **clang 19 accepts**
  ([temp.friend]/1.3: a matching function template, the deduced specialization). A kiln
  conformance gap, separate row. The view must not depend on which way it goes (§3, QF).
- P5. The q/q2 pair in §0.

## 2. The answer is about entities, and position is explicit

`friend_binding(P′)` reports `{bound = first declaration, introduces}`. Both depend on
where the friend stands relative to the other declarations of the same entity, which the
view does not know for an added declaration. What the client needs is order-free for the
introducing forms: `struct C { friend void f(C); }; void f(C);` and the reverse order
declare **one** entity either way ([dcl.meaning.general]/2–3, [namespace.memdef]/3; the
later declaration redeclares the earlier). So:

- `Bound { rule, entity, .. }`: the friend's entity on P′ has a declaration other than this
  friend's own; `entity` is one such declaration of P (kept by identity, moved by its
  pasted copy): the latest ordinary one, else the earliest other friend's.
- `Introduces { rule }` (the client's `NotFound` for an as-written unqualified friend): no
  other declaration of the entity exists anywhere in P′.

For the non-introducing forms (qualified, template-id, tagless type) the entity must be
declared *before* the friend ([dcl.meaning.general]/3.4 "found by the lookup",
[temp.friend]/1). 3848 says the queried lookup's own failure is an answer, not an
excuse, so "the candidate was pasted after the friend" cannot be waved off as "P′ is
ill-formed". Hence `declared_before`:

- `Yes`: friend and entity are both kept, and P's declaration order already has the
  entity's first *visible-making* declaration before the friend; or the entity is in the
  frozen prefix and the friend is not moved before it (a kept friend never is).
- `Depends`: one of them is added. Contract: every P′ binds `entity` or binds nothing;
  never another entity. The client picks the paste, or passes an order hint (stage 4).
  For the introducing forms (arms U, CK) it is weaker still: the friend's entity is
  `entity` in every P′, and `Depends` only says P′'s `introduces` flag may be true.
- A kept entity declared after a kept friend is `NotFound`.

## 3. Tier boundary, form by form

Notation. `fd`: the friend's function declaration (`FriendTarget::Decl`). `N′`:
`View::place_of(fd)` (the anchor is the outermost class, so a class moved by `add` takes
its friends along; this already works for `stable()`). `Q′`: the namespace the qualifier
names in the view. "Refuse" is `Err(FriendRefusal { why, blame })`.

**Preconditions for every arm but F0** (each a refusal with its own tally name):
- `-F:templated`: the class around the friend is templated or (in) a specialization
  (`View::in_templated`, `in_specialization`). Binding is per instantiation, at a point of
  instantiation the view has no model of.
- `-F:local`: a local class. Block scopes are not in the tables ([class.friend]/11).
- `-F:image`: `FriendFormAnswer::NotCarried`, or no extent / no written-reference table.
- `-F:linkage`: `ast.is_extern_c(fd)` or a C-linkage candidate (one entity across
  namespaces; `conflict_class` already sets these aside).
- `-F:block-extern`: `View::local_externs()` has the name in the searched namespace.
- `-F:layout`: the view creates or re-homes a namespace (edit front 0, ΔNames unknown).
  Stage 1 only: the proofs below were not done for it.

### Accept arms

| arm | form | answer | needs | proof sketch |
|---|---|---|---|---|
| **F0** frozen | any friend row, instantiated ones included | P's `{rule, bound}`, `declared_before: Yes` | friend's index < `edit_front()`, anchor not moved, P's `introduces == false`, `bound.is_some()`, row not `DEPENDENT` | P and P′ share the text before the front; a friend binds at its declaration; the bound declaration is in the prefix, so kept. `introduces == true` goes to arm U (the chain may gain or lose later declarations). |
| **U** unqualified function | `friend R f(P);` | `Bound{InnermostNamespace}` or `Introduces` | `stable(fd, N′)`; every function declaration of the name standing in `N′` exactly (kept table entries not `VIA_INLINE`, hidden included; `add`s; carried friends) is `ConflictClass::Plain`; no using-declaration of the name in `N′` (`table_usings`, `added_usings` empty) | The friend declares or redeclares a member of `N′` and nothing else is searched ([namespace.memdef]/3). Correspondence of two non-template functions is the parameter-type-list ([basic.scope.scope]/4). `stable` ⇒ both lists are the same types in every P′, so equal keys ⇔ one entity, in either order. A function template never corresponds to it. Return type or `noexcept` mismatch is an error elsewhere in P′. Using-declarations are refused, not reasoned about ([namespace.udecl]/10: kiln's `friend_befriends_using_target`). |
| **UT∅** unqualified template, nothing there | `template<..> friend R f(P);` | `Introduces` | no `FunctionTemplate` of the name stands in `N′` exactly (hidden, added, carried included) | Only a function template can correspond to a function template. No stability needed. This is R1(b). |
| **QF** namespace-qualified function | as written `friend R Q::f(P);`, or any function friend asked with `as_if` | `Bound{Qualified, declared_before}` or `NotFound` | qualifier resolved (§3.1); `stable(fd, N′)` (types are read at the friend, not in Q′); candidates = functions of the name standing in `Q′` or its inline set, hidden included, using-shadows excluded (P1); all `Plain`; **no function template of the name there** (P4); at most one entity with the equal key (P2) | [dcl.meaning.general]/3.4: the declaration must correspond to one found in the nominated namespace; one namespace holds at most one function per parameter-type-list. `NotFound` when no key is equal. With a template present the answer depends on P4 → refuse `-F:template-candidate`. |
| **TI** template-id (stage 2) | `friend R g<A>(P);`, `friend R Q::g<A>(P);`, and those with `as_if` | `Bound{Ordinary or Qualified}`, `Found(list)`, `NotFound` | §3.3 | §3.3 |
| **TY** type friend (stage 3) | `friend D;`, `friend class Q::D;`, `friend D<int>;` | P's `{rule, entity}` | the friend's type passes tables A and B at `N′` with rule K (`row_rule`, `written_scan` on `FriendTarget::Type`) | Not found is ill-formed (no introduction), so table A's *Bind* is exactly "same entity in every P′". No new proof. |
| **CK** class-key (stage 3) | `friend class D;` | `Bound{InnermostNamespace}`, `Bound{EnclosingClass}`, `Introduces` | rule K for the classes around; `lookup_in_namespace`-style read of the name in `N′`: every result is `Own` (not inline, not using, not directive) and a class, at most one entity; `Side::Class`'s non-class test clean | Exact-scope class: introduce-then-redeclare is one entity, as U. Any subtree route (WP-4009: inline namespace, using-shadow, directive) binds a *different* entity than an introduction would, by position → refuse `-F:subtree` until the order hint. A direct member of an enclosing class of that name moves with the class. |

### Refusals that stay (each needs the exact path, and why)

- Friend function template with a same-name template in `N′`/`Q′`: redeclaration is
  template-head equivalence plus constraints ([temp.over.link]/6–7). That is WP-4012's
  problem; the friend query takes its arm when it lands, not before.
- Class-qualified friends (`A::m`, constructors, destructors, conversions): CONTENT of A.
  F0 covers the frozen case. A C1/C2-style arm is stage 4.
- Templated classes: pattern rows that are `DEPENDENT` get `Found` in stage 2 (lookup
  only). Deferred unqualified friends and instantiation rows after the front: refused.
- Class-key friends with a subtree route; friend class templates with a same-name template
  in `N′` (head match).
- A friend whose class has a base-specifier, when a name of its declarator could be found
  in a base's scope or the hierarchy is open (§3.2). Stage 1a refuses every base (K whole).

### 3.1 Resolving the qualifier

- As written: the declarator's nested-name-specifier rows (`RefRole::Nns`) go through
  table A like any other row of the signature (namespace or alias: *Bind*). A class
  qualifier is refused in stage 1.
- `as_if { global, path }`, spelled as the client would write it. `global`:
  `resolve_ns_path(tu, path)` under the view. Not global: the first component must be the
  only entity of its name on the chain from `N′` out (`scope_entities` at each level, the
  set version of `sole_on_chain`), a namespace or alias, and no class around the friend
  may declare a member of that name, nor a base hold it (§3.2: the first component is one
  of the checked names); then
  `resolve_ns_path` for the rest. Else `-F:qualifier`. An added namespace alias is
  refused (position).

### 3.2 Rule K narrowed to names (K′, stage 1b)

The client's expectation is right, with four additions. What a base-specifier can change:
- *The friend's own name:* nothing in arms U, UT∅, QF. An unqualified friend function is
  matched in the innermost namespace only ([namespace.memdef]/3; kiln
  `hidden_friend_redecl_set(ctx, ..)`), a qualified one in Q; no class scope is searched.
  ([class.friend]/11 is local classes, refused.) It **is** a class-scope lookup for an
  unqualified template-id (`lookup_name_dn`), a class-key friend and `friend D;`: there the
  friend's name joins the checked names (stages 2, 3).
- *Names in the declarator:* every unqualified name (a qualified name's first component;
  an elaborated specifier's name; the first component of a non-global `as_if` path) is
  looked up in the class and its bases before any namespace. Names after `::` are not.
- *Dependent bases:* the friend's class is not templated (`-F:templated`), so its bases
  are concrete; but a CRTP base is instantiated after the front and its content is not
  vouched for (table C: C1 only). "Found in the base" is bounded from the patterns (below).
- *Using-declarations in the class:* `using Base::type;` is a direct member whose target
  is base content. A checked name that binds to a `UsingShadow` member is refused.
- *The base-specifier's own name* may rebind, giving another hierarchy: it must *Bind*.

**K′.** For each class around the declaration (non-templated, as today) and each checked
name `n`, refuse unless all hold; with no base-specifier nothing changes:
1. `-C:K-base-name`: each base-specifier is a class name or a template-id of a class
   template, namespace qualifiers only (no typedef, alias template or class qualifier),
   and its `RefRole::Base` name row passes table A's *Bind* (kept: not in ΔNames; moved:
   `sole_on_chain`). Its template arguments are not read.
2. `-C:K-base-open`: the *hierarchy* H is closed: each base class; for a specialization,
   its template's primary pattern and **every** partial and explicit specialization in the
   unit (`templates.partials_of`, `specs_of`), whichever P′ selects; recursively the bases
   of each, a dependent base counting only as a template-id of a known class template.
   A base that is a template parameter, `typename T::x`, a pack, `decltype`, or a
   pattern with a dependent `using`/`using enum` the table does not key, or more than 64
   levels / 256 nodes: open.
3. `-C:K-base-found`: no node of H has a member-table entry for `n` (`lookup_local`), and
   `n` is not the name of a class or template of H (injected-class-names).
4. `-C:K-using`: `n` does not bind to a using-shadow member of a class around.

Then tally `+C:K-bases` and continue as K does today (direct member, or namespace rules).
*Proof.* (1) fixes the templates H is built from in every P′. The view moves text and
writes none, so every class a base specialization can be instantiated from is in H (2),
and a member's name is syntactic in its pattern. By (3) class-scope lookup of `n` finds
nothing in any base in P or P′ ([class.member.lookup]); a direct member is found first in
both, with the same text (4 excludes the one whose meaning is base content). So `n` is
resolved exactly as with no base, which is rule K's premise. The `injected-own` arm is
unaffected: a class's own name is found in its own scope before its bases.
*Cost.* H once per class with bases, O(|H|), memoized; one table probe per node per
name, memoized per `(class, n)`: O(names × |H|) on first use, O(names) after.
*Reach.* `friend bool operator==(const It&, const It&)` under `iterator_facade_base`
answers; one naming `reference` or `value_type` refuses (found); `ilist_node` is open
(`ilist_node_impl : OptionsT::node_base_type`).
*Placement.* Cheap, and safe by the proof, but it edits `View::classes_around_k`, which
3848's landed conflict test shares, and §4.3.1 wants an arm of its own with carrier, twin
and the six-seed run. So 1a keeps K whole and 1b is this arm alone.

### 3.3 Template-id friends (stage 2)

Three steps. Only the first two are structural.

**(a) Candidate set S, a proven superset of what any P′ lookup finds.**
- Qualified: function templates of the name standing in `Q′` or its inline set, minus
  using-shadows (`friend_spec_lookup` filters them). A template only hidden friends
  declare: `-F:hidden-template` (clang rejects it, kiln not probed).
- Unqualified ([temp.friend]/1.1, ordinary lookup): rule K′ on the name, no direct member of that
  name in a class around the friend; then the union of `scope_entities(x, name)` for each
  `x` from `N′` out. A superset: `scope_entities` unions own set and directive closure.
- *Shadow pruning* (needed for R1(a)): drop candidate `c` at an outer level when a kept
  candidate `c′` stands at a strictly inner level and is visible whenever `c` is:
  (s1) the friend is kept and `c′`'s first non-friend declaration precedes it; or (s2) the
  friend is moved, `c` and `c′` are both kept, and `c′`'s first non-friend declaration
  precedes `c`'s. Only when no namespace on the chain has a using-directive edge in the
  view (`View::edges` empty: with directives, names appear at the common ancestor,
  [namespace.udir]/2, and "level" stops being the namespace). Proof: unqualified lookup
  ends at the first scope where a declaration is found ([basic.lookup.unqual]/1).
- A refused `scope_entities` (`None`) or a `NotRecomputed` using-declaration: refuse.

**(b) Classify each candidate T against the friend's type F and written arguments.**
Needs `stable(fd, N′)`, plus the same scan over `FriendForm::args` (`written_args_scan`)
and the return type (see §4, change 3).
- *Eliminated* (T stable: R0 in stage 2): arity or `...` differs with no function
  parameter pack in T; more explicit arguments than parameters with no pack; a rigid
  clash (the same position holds two different non-dependent canonical types, or
  different type constructors above a dependent leaf).
- *Viable*, arm **D+** (bare-parameter deduction): T's head is only unconstrained type
  parameters without defaults or packs; no requires-clause anywhere; neither side writes
  an exception specification; each parameter and the return type is either non-dependent
  and canonically equal to F's, or exactly one of T's parameters `U`, bound consistently;
  every template parameter is deduced or written; T's extent passes table A/B rows (a
  signature that names nothing but its own parameters passes trivially). Proof:
  [temp.deduct.decl]/1 with P = `T` ([temp.deduct.type]/8) cannot fail.
- *Viable*, arm **X** (transfer): T is the template P's own binding chose
  (`spec_info(friend_binding(d).bound).template`), T and F stable, T unconstrained.
  Matching is a function of F, the arguments and T's type alone.
- Otherwise *Unknown*.

**(c) Decide without ranking.**
- S empty, or all eliminated → `NotFound`.
- One candidate not eliminated, and it is viable → `Bound`.
- Arm **X-set**: the not-eliminated candidates are a subset of `FriendForm::found` on P,
  contain P's choice, all stable and unconstrained → `Bound(P's choice)`. Proof: the most
  specialized template of a set stays the most specialized of any subset containing it
  ([temp.func.order]/2 is pairwise), and its type is unchanged. This is the common
  "everything moved together, requalify" case.
- Else `Found(not eliminated)`. The request's repro lands here: both `g(U)` are D+
  viable, the constrained one is new, ranking needs [temp.constr.order].
- `DEPENDENT` pattern rows: step (a) only → `Found(S)`.

R1(a): `inner::g` precedes `acme::g`, both kept, no directives → (s1) or (s2) prunes
`acme::g`; D+ → `Bound{Ordinary, acme::inner::g}`; `Depends` if `C` is the moved thing.

## 4. Interaction with the 3848 machinery

Reused as is: `place_of`, `anchor`, `stable` (tables A–C, K, E1/E2, injected-own),
`edit_front`, `delta_names`, `summary`/`put_summary`/`conflict_class`, `friends()`
(`FriendIndex`), `scope_entities`, `edges`, `resolve_ns_path`, `local_externs`, the
tally. The friend's own class as a parameter type is the `injected-own` arm.

Required changes (small, each a review point):
1. **Per-declaration keys.** `summary` puts one entry per *entity* (`Two`, `ast.first`).
   Arm U must compare the friend's own key with each *declaration* standing in `N′`,
   since the question is exactly whether P's entity grouping survives. Add
   `View::standing(ns, name) -> Vec<(DeclId, ConflictClass)>` (kept redeclarations
   semantically in `ns`, adds, carried friends), memoized like `summaries`.
2. **Friends left behind are not a partial move, for this query only.** `partial_move`
   returns true when any redeclaration is not removed, friend declarations included, and
   3848 documents that as an over-refusal. The friend query is the tool for that case:
   moving every namespace-scope declaration of `f` while `C` keeps `friend void f(C);` is
   well-formed (the friend introduces a new hidden `legacy::f`). Pass an explicit
   `Friends::Detached` argument down `partial_move` (no mode cell on `View`); namespace
   lookups keep refusing.
3. **Return type and declarator-id arguments in the scan.** `written_types` reads a
   function's parameters only. Rows in the return type are already checked by table A
   (they are in the extent), but table B is not run on it. Arms QF, D+ and X need it
   (deduction reads the return type). Add it for friend queries only.
4. **Carried template-id friends.** `Side::Specialization` keeps refusing 3848 lookups of
   the name in the new namespace; the friend query answers the friend itself by arm TI.

New carriers and hazards friends add:
- *Entity split and merge.* A friend that introduced `f` in P, with the namespace-scope
  `f` moved away, introduces a different entity on P′ (`Introduces`); a carried friend
  can merge with a destination function of the same parameter-type-list. Arm U answers
  both from keys. 3848's `dest_conflict` keeps refusing the *lookup* of that name.
- *Hidden friends.* Never found by ordinary lookup (`own_set` skips `ADL_ONLY`), always
  found by redeclaration matching (U, QF: P1). A hidden entity becomes visible when a
  namespace-scope redeclaration is added; shadow pruning therefore keys on the first
  non-friend declaration.
- *Position.* §2. No existing rule covers it: 3848 is an end-of-unit answer.
- *ΔNames* is unchanged (a carried hidden friend changes no ordinary lookup). Several
  friends from one macro expansion have no distinct extent: `-F:image`.

## 5. Contract (spec/ast.md §23.8, one paragraph) and API

> **Friend binding under a view (WP-4001).** `FriendView::binding(friend, as_if)` answers,
> for a `Friend` declaration of the unit and a view V, what that friend declaration (with
> its name written `Q::name` when `as_if` is given) binds in the programs V stands for
> (§4.3.1: each added declaration pasted anywhere in an opening of its destination). If
> P′ is well-formed apart from the queried friend's own match and the answer is not a
> refusal, then on P′: `Bound { declared_before: Yes }` is the entity the friend declares
> or names. `Bound { declared_before: Depends }` never means the friend binds a different
> entity, for any kind of friend. For a friend that may introduce (an unqualified function,
> function template or class-key friend matched in its innermost enclosing namespace), the
> friend's entity is `entity` in every P′: where the paste puts the friend first, it
> introduces the entity and the later declaration of the same signature redeclares it
> ([namespace.memdef]/3), so the answer is still `entity` and only `FriendBinding::
> introduces` differs. For every other friend (qualified, template-id, type), it binds
> `entity` where P′ declares `entity` before the friend and binds nothing otherwise.
> `Introduces` means no other declaration of the friend's entity exists; `NotFound` and `Ambiguous` mean the friend
> matches nothing or several; `Found(list)` means the friend binds a member of the list or
> nothing (for a `DEPENDENT` row: lookup finds a subset of the list), the choice left to
> template partial ordering and constraints, which the view does not decide. Entities are
> compared as redeclaration chains, not by `FriendBinding::bound`. A refusal is retried on
> the exact path (§4.3.3). Accept arms are closed and deny by default; each has a tally
> name, a generator carrier and a live negative twin.

```rust
// crates/kiln_ast/src/friend_view.rs (View's fields used become pub(crate))
pub struct FriendView<'a, 'c> { /* owns one ns_lookup::View: indexes and memos shared */ }
pub struct AsIf<'p> { pub global: bool, pub path: &'p [Symbol] }
pub enum BeforeFriend { Yes, Depends }
pub enum FriendAnswer {
    Bound { rule: FriendBindingRule, entity: DeclId, specialization: bool,
            declared_before: BeforeFriend, ns: NsRef },
    Introduces { rule: FriendBindingRule, ns: NsRef },
    Found { rule: FriendBindingRule, templates: Vec<DeclId>, exact: bool },
    NotFound, Ambiguous(Vec<DeclId>),
}
pub struct FriendRefusal { pub why: &'static str /* tally name */, pub blame: DeclId }
impl<'a, 'c> FriendView<'a, 'c> {
    pub fn new(ast: &'a Ast, cf: &'c NsCounterfactual<'c>) -> Result<Self, NsViewError>;
    pub fn binding(&self, friend: DeclId, as_if: Option<AsIf<'_>>)
        -> Result<FriendAnswer, FriendRefusal>;
}
```

`specialization: true` means `entity` is the template whose specialization is befriended
(the specialization may not exist in P). With `NsCounterfactual::NONE` every arm must
reproduce `friend_binding(d)` (a self-check test over the whole friend corpus).

**Cost.** Setup: `View::new` plus the indexes 3848 builds lazily, once per view, shared by
all friends. Per query: `stable(fd)` is O(signature rows), memoized; `standing(ns, name)`
is O(declarations of that name there), memoized per `(ns, name)`, so the as-written and
`as_if` queries of all friends of one name share it; the chain walk is O(depth) memoized
`scope_entities`; classification is O(|S| · signature). So O(signature + candidates of
the name) per query. Scaling test in `view_steps` units: 2,000 friends × 2 queries against
500 must be 4×.

**Agreed by the client:** `declared_before`; `Introduces` distinct from `NotFound`;
`Found` as a superset; `as_if` as spelled (`global` + path); entity = chain.

## 6. Test plan

- **Differential harness** `assert_friend_view_matches_move(u, cf, friend, as_if)` next to
  `assert_view_matches_move` (crates/kiln_parse/tests/ns_qual_lookup.rs; reuse
  `moved_sources`, unique comment tokens, `parse_moved`). For each of the two extreme
  pastes: find the friend by its token, read `friend_binding` on P′, render the entity as
  the sorted `(namespace path, declaration text)` of its chain minus the friend's own
  declaration (a specialization: its template's chain), empty = `Introduces`. For `as_if`
  the harness also rewrites the declarator-id to `Q::name` at `name_loc`. P′ is parsed
  with errors kept: errors only at the friend's declarator are the queried failure
  (`bound=none` ⇒ expect `NotFound`/`Ambiguous`); any other error skips the paste.
  Checks: `Yes` ⇒ equal at both pastes; `Depends` ⇒ equal at both pastes for arms U and CK,
  equal or unbound for the others, with a generated case of each per arm; `Found` ⇒ bound ∈ list or unbound;
  `exact` ⇒ `FriendForm::found` on P′ equals the list.
- **Friend rows on every existing view test and generated unit**: every `Friend` × {as
  written, `as_if` each namespace the view touches, `::`-qualified and not}.
- **Generator gadgets** (each with a negative twin where P and P′ really differ and the
  view must not answer the P value): target moved, friend stays (split); class moved,
  target stays; both moved; same-key function waiting in the destination (merge);
  same-name different key; an earlier hidden friend of another class (P1); inline
  namespace twin (P2); using-declaration of the name in `N′` (refused); for K′ (1b):
  a base (plain, CRTP, through a partial and an explicit specialization, two levels) whose
  member type, injected name or in-class `using` shadows a parameter type or the `as_if`
  head (each live), an open base, and a base holding only unrelated names (answers); friend's parameter type
  rebinding at the destination (table A, live); function template of the name in
  `Q′` (P4, refused); template-id with inner/outer templates in both orders (pruning);
  constrained arrival before and after the class (the q/q2 pair: must be `Found`, never
  `Bound`); `extern "C"`; local class; class template pattern.
- **Coverage gate**: each accept arm (`+C:K-bases` in 1b, `+F:F0`, `+F:U-bound`, `+F:U-introduces`, `+F:UT0`,
  `+F:QF-bound`, `+F:QF-notfound`, later `+F:TI-*`, `+F:TY`, `+F:CK-*`) hit at least 10
  times matched in the default run and 50 in the full run; each gated refusal once. An
  arm with no hits fails the test.
- **Must-answer**: R1(b) as written → `Introduces{InnermostNamespace}` (stage 1). R1(a)
  as written → `Bound{Ordinary, acme::inner::g}`, and the Q repro with `as_if ::acme` →
  `Found([constrained, unconstrained])` (stage 2; asserted as refusals in stage 1).
- Refusal histogram printed per `why`, so the client can report real rates. K is counted
  under its own names from 1a on: `-C:K-bases` (a base-specifier; 1b splits it into
  `-C:K-base-found`, `-C:K-base-open`, `-C:K-base-name`, `-C:K-using`) apart from `-C:K`
  (templated, specialization, non-class context). `FriendRefusal::why` carries them.

## 7. Stages (one PR each)

1. **Function friends by key**, two PRs.
   - **1a.** `FriendView`, the answer and refusal types, tally names (K split as in §6);
     changes 1–3 of §4; arms F0, U, UT∅, QF (namespace qualifier as written and `as_if`);
     harness, gadgets, gate; spec §23.8 with the agreed contract. Rule K whole. About ten
     accept paths, all resting on proofs 3848 already has. Answers: target moved / class
     moved / both moved / requalify, for non-template function friends of base-less
     non-template classes, and R1(b).
   - **1b.** K′ (§3.2) as one accept arm `+C:K-bases` in `classes_around_k`, for friend
     queries and 3848's `stable()` together; its twins and carriers; §4.3.1 table C row K
     rewritten; six-seed full run. Starts as soon as 1a is in review (it touches
     `ns_lookup.rs` only). Adds friends of classes with bases, CRTP facades included,
     whose declarators name nothing a base could hold.
2. **Template-ids.** §3.3: S with pruning, elimination, D+, X, X-set, `Found`, dependent
   pattern rows. R1(a) and the Q repro.
3. **Class friends.** TY, CK, friend class templates with no same-name template, `as_if`
   for classes (one class entity, all results tags).
4. **Completeness, by the client's refusal histogram:** order hint (`AddsFirst` /
   `AddsLast`, exactly the harness's two pastes, turning `Depends` into `Yes`/`NotFound`
   and making `Found` exact); names found in a frozen base (C1) for K′; class-qualified members by C1;
   instantiated rows; `-F:layout`.

Not planned: structural partial ordering, subsumption, satisfaction (sema's deduction
mutates the `Ast`; a finished-unit query cannot call it).

## 8. Risks, and when to route everything to the exact path

- **Position is new ground**: "visible whenever" and "in either order" are claims 3848
  never made. `Depends` is the default once anything is added; `Yes` only from P's order.
- **`stable()` was built for conflict tests** ("may conflict"); here it gates a positive
  answer. Same proofs, but the generator must show equal-key and different-key twins per
  carrier, not only different entity counts.
- **Kiln-specific behaviour is the oracle** (P1, P2, P4). If P4 is fixed, arm QF's refusal
  becomes an arm of §3.3; the P4 row must name this note.
- **Rule K refusals** dominate 1a on CRTP-heavy code (the client expects it on LLVM
  lib/Support). 1b is the answer; open hierarchies (`ilist_node`) stay refused.
- **Review cost.** #1020 took 16 rounds. 1a is "ten proofs", 1b one; stage 2 (pruning,
  D+) is where a second deadlock could start.

Route all friend queries to WP-3994 instead if any of these holds:
1. The client applies one concrete paste anyway and can batch a destination's
   requalifications into one overlay (one reparse per destination per unit, ranking and
   constraints included), and a move evaluates under a few dozen (destination × unit)
   pairs: then skip stages 2–4.
2. Stage 1's histogram on the client's corpus answers under about half of friend rows.
3. After stage 1 lands, the harness finds an unsound accept arm twice.
4. The snapshot-prefix reparse (WP-3848 follow-up) gets under ~100 ms per unit.

My recommendation: build stage 1 now, measure, and decide stage 2 on the histogram.
