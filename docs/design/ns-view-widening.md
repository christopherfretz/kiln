# WP-4032: namespace-lookup view, completeness after the LLVM tally (design)

2026-12-02. Status: proposal; nothing lands from this note. Basis: kiln main `b0b2e4930`
(`crates/kiln_ast/src/ns_lookup.rs`, spec/ast.md §4.3.1, `crates/kiln_parse/tests/ns_qual_lookup.rs`),
the WP-3848 redesign notes, and an LLVM 19.1.7 lib/Support + lib/IR refusal tally (216 TUs, 579,611 lookups). Clause paragraphs are N4950's; the implementer re-checks
them against the draft kiln follows. Everything stays deny-by-default: each arm below is a closed
condition with a proof sketch; nothing accepts by default.

**What was run** (throwaway worktree, removed): an env-gated prototype of exact ΔNames, the floor and
the implicit-allocation arm re-ran the LLVM tally (same harness, 216 TUs, 579,611 calls); three probes
ran against the view, with clang++-19 and kiln as oracles for P′. Later stages are estimates.

## 0. Findings that change the plan

| run | refused | top rules |
|---|---|---|
| main | 7.20% (41,727) | not-signature 20.6k, A:delta 17.2k, no-table 2.4k, C:T 1.3k |
| exact ΔNames for new namespaces only (§1) | 5.84% (33,857) | not-signature 22.8k, C:T 5.4k, no-table 2.4k, A:delta 1.3k, A:E2 1.2k |
| + paste floor = first removed declaration (§2) | 2.39% (13,867) | not-signature 8.4k, C:T 2.4k, A:delta 1.3k, no-table 0.8k, A:E2 0.5k |
| + implicit allocation functions (§4) | 2.39% (13,847) | not-signature 9.2k (the 780 moved there), C:T 2.4k |
| floor only, ΔNames as on main | 3.58% (20,769) | A:delta 11.4k, not-signature 7.8k, no-table 0.8k |

1. **The ΔNames fix alone is worth 1.4 points, not the 2.9 the tally predicted.** With the front at 0
   the declarations it clears fall to the next rule (`-C:T`, `-A:E2`, `-A:content`). The front is the
   bigger lever (3.6 points alone); the two together give 4.8.
2. **The tally's rule "a signature that writes no ΔNames name is stable without the type test" is
   unsound** (§3.1, counterexample checked with clang and kiln). It is not adopted.
3. **A floor does not clear every header.** The tally's moves remove a function's header declaration
   too, so the front sits at that header declaration, and templates of later headers are still tested
   (8.4k `-not-signature`, all in headers). Function templates need a real arm (§3.2) to go below 2%.
   The implicit-allocation arm gains nothing by itself for the same reason: the sets it clears also
   hold `Support/Allocator.h`'s templated `operator new`/`delete`.
4. **Live hole on main, independent of this WP (H1, §1.2).** `namespace Ap { inline namespace A { void
   g(); } } namespace Ap { namespace N { void h(int); void h(long); } }`, view: new `N` in `Ap::A`, `g`
   moved into it. `lookup_in_namespace(Ap, N)` answers two namespaces (`N@2 own; new:N inline(A)`). In
   P′ the later `namespace N` *extends* `A::N` ([namespace.def.general]/2 searches `Ap` and its inline
   namespace set), so there is one; clang and kiln accept P′. The harness cannot see it:
   `moved_sources` returns `None` for every view with `new_ns`, so **no new-namespace view has ever
   been checked differentially.**

## 1. ΔNames when the view creates a namespace

### 1.1 Decision
`View::delta_names`: with `new_ns` non-empty and `rehome_ns` empty,
ΔNames = carried names of `add`/`remove` (as today) ∪ { `n.name` for n in `new_ns` },
unless **N1** holds, then "all names" as today. `rehome_ns`, an added/removed using-directive or alias,
and unknown carried names keep "all names".

- **N1 (directive or alias writes a new name).** Some using-directive or namespace-alias-definition
  of the unit, block scope included, writes a component spelled like a `new_ns` name (rows of role
  `UsingDirective`/`NamespaceAlias` and their `Nns` chain, indexed by `RefIndex::udir`/`alias`; one
  without rows counts as writing it). Its own rule in the tally: `-N:directive`.
- **L1 (fix for H1), in `check_layout_names`.** For a new namespace `N{parent p}`: walk up from `p`
  while the namespace walked from is inline in its parent; if such an ancestor declares a namespace
  named `N` (`lookup_local`, kind `Namespace`), return `Unanswerable(that namespace)`. Today only `p`
  and `inline_set(p)` (downward) are checked.

### 1.2 Hazards a new namespace adds, and what closes each
| hazard | closed by |
|---|---|
| H1: the name is not fresh: a namespace `N` in `p`'s inline namespace set, or in an ancestor whose inline set holds `p`; P′ extends it instead ([namespace.def.general]/2, /10) | `check_layout_names` (down) + **L1** (up) |
| H2: `N` equals a class/function/variable of `p` or its inline set | ill-formed or refused: `check_layout_names` (existing) |
| H3: `N` equals a name of an *enclosing* scope or one a directive brings in; a kept `N` or `N::x` after the opening now finds the namespace ([basic.lookup.unqual]/1; in a nested-name-specifier only namespaces and types count, [basic.lookup.qual.general]/1) | `N` ∈ ΔNames: every such row is `-A:delta` |
| H4: `using namespace N;` or `namespace X = N::Y;` later in the unit binds to the new `N` ([basic.lookup.udir]/1: only namespace names are considered); then names *outside* ΔNames change for every lookup through it | **N1**; for the directives a query walks, `touches_names` already refuses |
| H5: new *inline* namespace: its members are found in `p` ([namespace.def.general]/7-10) | its members are the adds (carried names ∈ ΔNames) and new namespaces (their names ∈ ΔNames); the engine's `inline_set`/`NsHeld::Inline` answers the structural part |
| H6: ADL: a moved class's associated namespace becomes `N` (and `p` if inline; [basic.lookup.argdep]/3) | ADL runs only in operands; table B refuses every operand, so no accepted signature reads it. Unchanged from real destinations |
| H7: `void N::f() {}` (qualified declarator) rebinding to the new `N` | such a definition must inhabit a namespace enclosing its target ([dcl.meaning.general]/3); then the old `N` is found in the definition's own scope or by a directive at the same level, so the new `N` either cannot hide it (declared further out) or is found at the same level (ambiguous: ill-formed, outside the contract) or is refused by H1/H2. Add a negative twin anyway |

Probe for H4 (the exact-Δ prototype *without* N1 answered two entities; P′ has one per clang and kiln):
```cpp
struct T {};
namespace A { namespace O { namespace Q { struct T {}; } } using namespace O; void g();
  namespace B { using namespace Q; void f(T); void f(::T); } }   // view: new Q in A::B, g moved into it
```

### 1.3 Proof sketch (Lemma Δ)
Let D be a kept declaration, P′ any program of the view, n ∉ ΔNames a name D's signature writes.
- Unqualified lookup searches the scopes enclosing D and, per scope, the namespaces nominated by
  directives active there ([basic.lookup.general]/2-3, [basic.lookup.unqual]/1-4, [namespace.udir]/2-3).
  The enclosing namespaces are the same (no re-homing). The nominated namespaces are the same: none is
  added or removed, and each written directive name binds as in P, because only namespace names are
  considered ([basic.lookup.udir]/1), the only new namespace names are the `new_ns` names, and none is
  written (¬N1).
- In each searched namespace the declarations of n are P's, minus removed, plus added. Since n is
  neither an added/removed/carried name nor a new namespace's name (fresh by H1/H2), the set is P's.
- Qualified lookup in a namespace ([namespace.qual]/1-2) reads the same sets through the inline
  namespace set and the directive closure; a new inline namespace adds only adds (H5).
- Class-scope lookups are not covered by Δ: they stay under CONTENT (C1/C2) and rule K.
So every Bind step of table A for a kept declaration holds exactly as today's proof assumes. For a
moved declaration nothing changes: `sole_on_chain` already walks `NsRef::New` places. ∎

## 2. The edit front, and where a new namespace opens (contract proposals)

**C-A (clarification, no client action).** A new namespace has one or more openings, each anywhere in
an opening of its parent (recursively for a new parent); its adds go anywhere inside them. So without
a floor its front is the first opening of its nearest real ancestor, not 0 (0 only under the TU).

**C-B (opt-in, the client must agree): a paste floor.** New field `NsCounterfactual::floor:
Option<DeclId>`, a namespace-scope declaration F of the unit (lexical context a namespace, the TU, or a
linkage/export block; valid extent; not implicit, not an instantiation; else a new
`NsViewError::BadFloor(F)`). The client promises: **in P′ no pasted token and no opening of a new
namespace precedes F's first token.** The contract's "for every placement" then ranges over the
placements at or after F. `None` keeps today's contract.

`edit_front()` = min( index of each removed declaration,
                       for each destination t: max(first opening of t's nearest real ancestor, F) ).

- *Proof.* R0 is unchanged: the tokens before the front are P's tokens, C++ binds names in one pass
  ([basic.lookup.general]/2: only declarations that precede the point), so every declaration created
  before the front has P's meaning. `d.index() < front` means d was created before F's first token was
  read (ids are handed out in parse order; an instantiation or late-parsed member created later gets a
  later id, the conservative side). F at namespace scope guarantees no function, typedef or class
  definition with a smaller index contains F.
- *Trade-off.* The client loses placements before F (it could paste into an earlier opening, for
  example one in a header, only by naming an earlier F). A violated promise is a silently wrong
  answer; kiln cannot check it. `NsCounterfactual` is built by struct literal, so the new field breaks
  client code without `..Default::default()` (pair it with WP-3890's `NsView` rename if still planned).
- *Why not pin by fiat* ("after the last `#include`", "after the first removed declaration"): a view
  that only adds removes nothing, the AST has no "include block", and a cross-file move pastes into a
  header. The client knows where it writes. Typical F: the first moved declaration, or the first
  declaration of the main file.
- *Does R0 then clear header declarations?* Only when every removal is in the main file (finding 3).

## 3. `-not-signature`, `-C:T`, `-A:typedef`

### 3.1 "Writes no ΔNames name ⟹ stable" is unsound
A signature's meaning depends on the meaning of the entities it names, transitively; ΔNames only bounds
the first step. Checked (clang 19 and kiln reject the P′ analogue as a redefinition of `f`):
```cpp
struct K {};  typedef ::K G;  namespace B {}
namespace A { struct K {}; typedef K KT; void f(KT); void f(G); }   // move A::K to B: ΔNames = {K}
```
Neither signature writes `K`. P: two entities. P′: `KT` is `::K`, one entity. The view refuses today
(`type_id` → `stable(KT)` → R1 → `-A:delta`), and must keep doing so. The same holds under a
template-head (`template<class U> void f(U, KT); template<class U> void f(U, G);`), and for a class
template redeclared after the front with a default that reads a moved name. So: `-A:typedef` gets no
arm (its recursion is already exact); `-C:T` and function templates get the arms below.

### 3.2 FT1: function template, type-only signature (`+FT:type`; this is WP-4012)
The question is only whether kept declarations of one name still pair up as the same entities. Two
function templates correspond iff their template-heads, return types, parameter-type-lists and
trailing requires-clauses are equivalent ([basic.scope.scope]/4, [temp.over.link]/6-7), and equivalence
compares dependent names **by the name only, not by what lookup finds** ([temp.over.link]/5). kiln does
exactly that: `Sema::signatures_correspond` (templ/equiv.rs) over canonical types and `profile_expr`
("unresolved names are (qualifier, name, template args); the declarations lookup found are not part of
the profile"). Lookup at instantiation ([temp.dep.candidate], [temp.res]) takes no part in declaration
matching, so a moved declaration becoming visible at a point of instantiation cannot regroup templates.

A **kept** `FunctionTemplate` D at or after the front is stable when all of:
1. Extent and table present; rule K for the classes around it; no requires-clause; every template
   parameter is a type parameter without a type-constraint, or a non-type parameter whose written type
   passes 3. Default template arguments are not part of the signature ([temp.over.link]/6 compares
   kinds, types and constraints only): their rows are skipped when the parameter's extent gives the
   default's range (mirror `in_default_arg`), otherwise tested like the rest.
2. `written_types` returns: each non-type parameter's type, the declared return type, the pattern's
   parameter types.
3. `written_scan` gains these forms, all others still `-B:form`:
   - `PackExpansion`: recurse.
   - a non-type template argument that is exactly the name of one of D's non-type template parameters
     (or its pack expansion): no `scan.value` (a leaf compared by position). `BumpPtrAllocatorImpl<A,
     SlabSize, ...>` and `std::array<T, N>` need it. Every other non-type argument stays a value.
   - dependent `typename A::b` / `A::template b<args>`: A must be a type that passes this scan and is
     dependent (a non-dependent A is a class qualifier: `qualifier_content`, unchanged); recurse `args`.
   - unconstrained `auto` / `decltype(auto)` **as the whole declared return type only**
     (`+FT:placeholder`): redeclarations must use the same placeholder ([dcl.spec.auto.general]); it
     reads no name.
   - an alias template-id (`alias: true`): the alias template's declaration precedes the front, is
     not moved, and every written argument is built only from D's template parameters, builtins,
     cv/pointer/reference, and class template-ids that pass rule T with such arguments (`-FT:alias`
     otherwise). Proof: its expansion is a fixed dependent structure; with no non-dependent class,
     enum or typedef leaf, substitution completes or evaluates nothing new.
4. Rows of the signature (bodies and default function arguments skipped as today): a row with no
   entity, `REF_DEPENDENT` set, `REF_UNRESOLVED` clear, `how == None`, role `Type`/`Template`/`Nns`
   is accepted (`+FT:dep-name`, by [temp.over.link]/5); own and local rows as today (`local_to` already
   covers template parameters); every other row goes through `row_rule` unchanged, so a class template
   named with dependent arguments still needs rule T, and a non-dependent type the whole of tables A-C.

*Proof sketch.* The canonical signature is a tree. Leaves: template parameters by (depth, index), fixed
by the kept head; builtins; names bound at D, the same entities by Lemma Δ and of stable identity by
tables A-C / rule T; dependent names, compared by spelling. Inner nodes are structural, or a class
template-id (rule T: identity-only defaults, a pure function of the arguments' identity), or an alias
template-id (item 3). No node evaluates a value or resolves a call. So D's canonical signature is the
same in every P′, and when every declaration of the set is stable the pairing is P's. ∎

**Stays refused, and why.** Operands and values (`decltype(e)`, `noexcept(e)`, non-type arguments,
array bounds), requires-clauses, type-constraints: a non-dependent sub-expression is resolved at the
definition by overload resolution and ADL, which read class content. A later arm FT2 can accept an
operand through an exhaustive `ExprKind` walk whose only accepted nodes are literals, D's parameters,
unresolved names, and nodes kiln marks type- or value-dependent, with every non-dependent
sub-expression a literal; it is not designed here. Also refused: moved function templates (`-FT:moved`;
`conflict_class` treats a template as conflicting with anything anyway), template template parameters,
abbreviated templates, templates with value defaults (rule T), any signature writing a ΔNames name.

### 3.3 T′: rule T for a class template redeclared at or after the front (`+C:T-late`)
`rule_t` today demands every declaration before the front. Relax per redeclaration r: r precedes the
front, **or** r is kept and each written-reference row inside r's default template arguments passes
`row_rule` as a kept declaration's row. The identity-only test on the defaults (`identity_only`) is
unchanged, and the template itself must not be moved.
*Proof.* An identity-only default is a pure function of the written arguments' identities, provided
its own names bind as in P (Lemma Δ) to type entities of stable identity (`type_id`). Which
redeclaration supplies it does not matter ([temp.param]: defaults merge). ∎
A default that reads a member, a value or an operand stays `-C:T` (`SmallVector<T, N = ...::value>`).

### 3.4 Two small arms measured as residue after stages 1-2
- **E2-kept (`+A:E2-kept`, 480 calls: `typedef struct LLVMOpaqueX *LLVMXRef;` in llvm-c headers).** In
  `declares_no_tag`: for a *kept* declaration with exact ΔNames, a tag declared inside its extent is
  accepted when the tag's name ∉ ΔNames. Proof: `struct S` finds an earlier `S` or declares one in the
  nearest enclosing namespace ([basic.lookup.elab], [dcl.type.elab]); by Lemma Δ the search result is
  P's, so it names or declares the same class. The extent-less-tag refusal and E2 for moved
  declarations stay.
- **Kept reference to the moved entity (`+A:delta-sole`, about 1.3k calls: helpers taking the moved
  class).** In `row_rule`, a kept declaration's *unqualified* row whose name ∈ ΔNames no longer refuses
  outright: it takes the branch a moved declaration's unqualified name takes, at D's own place:
  `sole_on_chain(entity, place_of(D), elaborated)`, then E1, then `type_id`. Proof: that test is
  placement-free. If the found entity is the only entity of its name on D's namespace chain in the
  view (directive closures included, via `scope_entities`), then in any well-formed P′ the name at D
  finds it or its pasted copy, which the contract identifies. Qualified rows stay `-A:delta`.

## 4. `-no-table`: the implicit allocation functions (`+I:alloc`)
[basic.stc.dynamic.general]/2 declares `operator new`, `new[]`, `delete`, `delete[]` implicitly at
global scope and says the declarations introduce no other name (not `std`, `std::size_t`,
`std::align_val_t`). kiln declares them **lazily**, at the first new- or delete-expression or the first
declaration of a global allocation function (`Sema::declare_global_new_delete`, new_delete.rs), so
their `DeclId` is that trigger's position.

Arm, in `stable_uncached` before the extent test: d is a `Function`, `DeclFlags::IMPLICIT`, no extent,
its name one of the four operator names, its semantic parent the TU, not in `add`/`remove`; **I1** every
`remove` entry's declaration is also in `add` (the view deletes no text); **I2** each class or
enumeration in its canonical parameter types is not moved or removed.
- *Proof.* The parameter types are compiler-provided (`std::size_t`'s type, `void*`,
  `std::align_val_t`), not found by lookup (/2), so no binding can change. The declaration exists in
  P′ because its trigger token does: before the front (then R0 already applies), or in kept or pasted
  text (I1). It is created before any user declaration of the same operator, which is itself a
  trigger, so its position in the entity is fixed.
- *A user replacement after the front* is tested on its own text by R1 (`std::size_t` is a typedef
  row); whether it redeclares the implicit function is exactly its own stability. *A moved
  replacement* makes P′ ill-formed ([basic.stc.dynamic.allocation]/1: global or class scope only),
  outside the contract. *A removed, not re-added one* fails I1 (`-I:lazy`).
- Without I1 the arm is unsound: deleting the only declaration that holds a new-expression makes the
  plain query on P′ find nothing.

## 5. Session reuse
The prototype did not change query time (163 s vs 172 s corpus total): the cost is the per-call
rebuild, above all `View::local_externs` (a scan of every declaration, run by `moved_block_externs` on
each lookup with a non-empty `add`), `extentless_tags`, `unit_finds` (a fresh `View` per call).

`NsSession<'a, 'c>`: `new(ast: &'a Ast, cf: &'c NsCounterfactual<'c>) -> Result<Self, NsViewError>`, then
`lookup(&self, ns, name)`, `resolve_path(&self, from, path)`, `closure(&self, ns)` with the free
functions' result types. The three free functions stay, as `NsSession::new(..)?.x(..)`.
- **Unit layer** (a function of the AST alone): `local_externs`, `unit_tags`, `tag_spans`, `dir_cache`,
  the `unit_finds` answers, the N1 index, next to the existing `WrittenRefs::ns_index`. Stored on the
  `Ast` the same way, stamped with `(decls.next_id(), written_refs.len(), lookup.len())`; a stamp
  mismatch rebuilds. One-shot calls get it too.
- **View layer** (lives in the session): every other `OnceCell` and memo of `View`. **Per-query
  state**, reset at each call: `fail`, `cut`, `unplaced`, `seen_max`, `using_stack`, `stable_busy`,
  `stable_depth`, `visible_busy`.
- **Invalidation is by borrow.** The session borrows `ast` and `cf` immutably: a changed view is a new
  session, and the AST cannot change under one. There is no invalidate call.
- **Replay rule.** Any memo whose computation can call `refuse()` stores the refusal and raises it
  again on a hit (`regroup_memo` and `scope_names` do; audit `friend_index`, `summaries`,
  `using_cache`, `holder_adds`, `visible`). An entry computed while `cut` is set is not stored (as today).
- **Test.** For every generated unit and view: the query list answered by fresh one-shot calls, by one
  session in order, and by one session in reverse order must agree, `Ok` and `Err` alike.
- **Target** (estimate): mean query 282 µs → under 30 µs; worst view 638 ms → under 60 ms. Restate
  spec §4.3.1 Cost per session.

## 6. Test plan
- **Harness first (PR 0, blocks every other stage).** `moved_sources` spells `new_ns`: `[inline]
  namespace N { adds }` at both extreme placements (start of the parent's first admissible opening,
  end of its last), nested for a new parent; with a floor, "start" is the first admissible position
  at or after F. Re-homing stays unspellable. Count matched answers under new-namespace views.
- **Generator.** New destinations: a new child of `A`, of `B`, of the TU, each also inline; floor ∈
  {none, first removed declaration, first declaration of `A`}. New gadgets that are queried but not
  moved (the tally's point): the carriers of the table below.
- **Carrier and live negative twin per arm** (a twin asserts that plain P and P′ really differ, and
  that the view refuses):

| arm | carrier | twin (must refuse) |
|---|---|---|
| exact Δ (`+N:fresh`) | overloads `f(S)`, `f(W<int>)`, something else moved into a new namespace | §1.2 H4 probe (`-N:directive`); a signature writing the new name; H1 probe (L1); H7 |
| floor (`+F:floor`) | header-shaped prelude overloads, floor after them | same unit, floor before the prelude typedef that reads the moved name |
| `+FT:type`, `+FT:dep-name`, `+FT:placeholder` | `isa`/`cast`/`operator==(ArrayRef<T>)`/`move` shapes after the front | §3.1 under a template-head; `decltype(probe(K()))` return; alias template with a class argument whose content the move changes |
| `+C:T-late` | `template<class X, class A = Alloc<X>> struct V;` redeclared after the front | redeclaration whose default names a moved type with a same-named outer type |
| `+A:E2-kept` | `typedef struct Opaque *Ref; void wrap(Ref); void wrap(int);` | the tag's name moved in or out of scope |
| `+A:delta-sole` | kept `f(M&)`, `f(int)` with `M` moved to an enclosing namespace | a second `M` on the chain (`-A:chain`) |
| `+I:alloc` | `::operator new` with a new-expression in a moved function | the only new-expression removed and not re-added (`-I:lazy`) |

- **Coverage gate.** Every new arm joins `STABLE_ARMS` (10 matched hits in CI, 50 in the full run),
  every new rule `GATED_RULES`; `+N:fresh` and `+F:floor` are tallied so the same gate covers them.
- **LLVM-shaped must-answer corpus** (fixed reductions beside the completeness corpus, each through
  `assert_view_matches_move` at both placements): `isa`/`cast`/`dyn_cast` (Casting.h); the
  `operator+`/`operator==` sets of APInt.h, StringRef.h, Twine.h; `operator==(ArrayRef<T>, ArrayRef<T>)`;
  `createStringError` (variadic template beside plain overloads); a function declared in the prelude
  and defined after the front (Assumptions.cpp); `pred_begin(BB*)`/`pred_begin(const BB*)` (CFG.h);
  `toString(Error)` beside `std::string` overloads; `wrap(Ref)` over opaque-struct typedefs;
  `::operator new` beside Allocator.h's templated one; helpers taking the moved class. Must refuse: a
  class whose out-of-line members stay behind (`structural`), `detail::frexp` → `llvm` (`-A:chain`).
- **Acceptance metric.** Re-run the LLVM tally driver (harness passes floor = first removed
  declaration; also report the no-floor rate) and re-run its sanity pass with new-namespace
  destinations included. Stages 1-2 raised `Ambiguous` answers from 2 to 99: sample those in the
  sanity pass. Targets, with a floor: **at most 2.4% after stage 2, 1.0% after stage 5, 0.5% at the end.**

## 7. Staging (one PR each; ordered by measured share, then risk)
| # | PR | refused after (LLVM) | risk |
|---|---|---|---|
| 0 | harness spells new namespaces + L1 (fixes H1). No arm | 7.2% | may expose more engine bugs in new-namespace views; that is its purpose |
| 1 | C-A + C-B floor (needs the client's agreement) | 3.6% (measured) | code low; contract: a promise kiln cannot check |
| 2 | exact ΔNames for new namespaces + N1 | 2.4% (measured, with 1); 5.8% without the floor | medium: first differential coverage of these views |
| 3 | session API | unchanged; time only | medium: the replay rule; no semantic change intended |
| 4 | FT1 (WP-4012) | about 1.4% (estimate: half of 9.2k; one operand-shaped overload spoils a whole set) | medium-high: new forms in `written_scan`; relies on the profile rules, pin them with a test |
| 5 | T′ | about 1.0% (estimate) | medium |
| 6 | `+I:alloc`, `+A:delta-sole`, `+A:E2-kept` | about 0.6% (estimate; `+I:alloc` measured as no gain before 4) | medium: `delta-sole` touches Bind for kept declarations |
| 7 | FT2 (operands), separate design | at most 0.5% (target) | high; only if 4-6 leave `-not-signature` on top |

Stage 3 touches the same file as 1-2: run it beside them only with an implementer willing to rebase.
If the client declines the floor, stage 2 goes first and stages 4-7 carry the rest. Refused at the end:
`structural` (out-of-line members left behind; that needs an API to move them, not an arm), `-A:chain`,
`-A:content`, `-B:value`, value-default templates.

## 8. Risks
- New-namespace views have had no differential oracle; H1 was found by reading. Expect more from
  PR 0. Do not land the ΔNames PR before PR 0 is green on the full generator run.
- The floor moves soundness to a client promise. If the client will not make it, the rate stays near
  5.8% until FT1 and T′ land.
- FT1 depends on kiln's equivalence being the canonical-form equality documented in profile_expr.rs
  and templ/equiv.rs. A change there silently breaks the arm: pin "a dependent name compares by
  spelling" with a unit test beside the twins.
- Not prototyped: N1, L1, C-A as specified (the prototype's front was simply the first removed
  declaration), I1/I2 (the prototype accepted every implicit extent-less function), and everything
  from the session API on. The measured rates are therefore slightly optimistic.
