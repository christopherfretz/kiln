# WP-5133 odr-use contract (PR A): the D3 entity-identity rule

Analysed head: `5c4799809c6d`. "At 5c48" below means the behaviour at that head.
Probe patch: `probe.diff` in this directory.
Probes: `probes/`; result rows: `results.txt`.

## Verdict: REPOINT

The D3 model itself is sound: a name kept by a template definition is a pattern witness, and a pattern
witness counts as a use until its unit is tracked. What kept producing fail-opens is not the model but two
places where 5c48 answers a question about an *entity* with a property of a *declaration* or of a *call
site*:

1. **Which entity a witness is for.** At 5c48 chooses by "is the named declaration function-local in a
   dependent context" and links copies only when the copy's entity is function-local. Both are properties
   of declarations. A block-scope `extern` is a function-local declaration of a namespace-scope entity, so
   F9 and four more variants fall through, in both directions.
2. **Where a witness is formed.** The witness is formed in some expression builders
   (`build_decl_ref`, `mark_function_referenced_as`), not at the mark sites. Any mark site whose
   template-definition branch is a separate `if !in_template()` guard has no witness (a static data member
   named by `o.m`, `mark_used_at`).

Both are closed by one rule each (below). No part of D3 has to be redesigned; one paragraph of the design
(§3.5) and the D3 paragraph of spec/ast.md §29.6.5 are wrong as written and are replaced. The change is
about 320 lines including tests, and it removes the 5c48 special case instead of adding another.

The 5c48 fix is an enumeration: F9, F10 and five further fail-opens found here (P2, F11, F12, F13, F14)
are all instances of the two points above, except F14, which is a missing mark site outside D3.

## 1. Why the kept positions are a closed class

`kiln_ast::builder::decl_deps` decides what an instantiation re-resolves:

- A declaration in a dependent context gives a name `ExprDeps::INSTANTIATION`, so the substituter rebuilds
  the expression and marks what the instantiation names. This covers members of the current
  instantiation, members of local classes, closure members, block-scope function declarations.
- The exception is `is_local_dependent_decl` (a parameter, a result name, a variable or binding whose
  context is a function): the name gets only `ExprDeps::LOCAL`. An *expression* with `LOCAL` is rebuilt
  (`needs_rebuild`), but a *type* does not carry `LOCAL`. `X<&s>` and `int a[&s != nullptr ? 2 : 1]` are
  evaluated at the definition and the type is shared by every instantiation.

So a position an instantiation keeps without walking it is one of:

- **K0** a non-dependent type or expression naming an entity the template does not declare (the case D3
  was designed for);
- **K1** a shared type (template argument, array bound, and everything built from them: alias, base
  class, `sizeof`, `new`, casts, lambda parameter and return types) naming a block-scope variable
  declaration of the template;
- **K2** an attribute argument copied verbatim (`cleanup(f)`: `copy_attrs` keeps the definition's
  function).

K1 exists only because kiln treats the address or value of a templated static as non-dependent
([temp.dep.constexpr]/5 makes it value-dependent). That is a conformance defect of its own (section 6):
when it is fixed, K1 shrinks to block-scope `extern` declarations, and the rule below stays correct.

## 2. The declaration-kind table

"Names" is the declaration the kept position holds; "uses" is what the instantiation odr-uses.

| # | declaration named in a kept position | names | the instantiation uses | 5c48 | with the rule |
|---|---|---|---|---|---|
| 1 | namespace-scope variable or function, member of a non-templated class, by id-expression or qualified name | the entity | the same entity | recorded | recorded |
| 2 | static data member (or member variable template specialization) by class member access `o.m`, `p->m`, `o.vt<long>` | the entity | the same entity | **missed (F13)**: no witness site in `class/member_expr.rs` | recorded |
| 3 | block-scope `extern` variable, namespace-scope declaration seen before the template | `first(D)` is the namespace entity | the same entity | **missed (F9)**: taken for a template local; the copy has the same first declaration, so nothing links | recorded directly |
| 4 | block-scope `extern` variable first declared in the template, namespace-scope declaration later | the template's own entity `f()::v` | the namespace entity the instantiation's declaration redeclares | **missed (P2)**: link dropped because the copy's entity is not function-local | recorded through the edge |
| 4b | as 4, never declared at namespace scope | `f()::v` | the instantiation's own entity | recorded | recorded |
| 5 | block-scope function declaration, in an expression or template argument | re-resolved (`INSTANTIATION`) | the namespace function | recorded at instantiation | same |
| 5b | block-scope function declaration first declared in the template, as `cleanup` function | the template's own entity | the namespace function | **missed (F11)**, IR calls it | recorded (edge and the attribute record) |
| 6 | block-scope variable the template defines: static, `thread_local`, constant automatic; in a block, a `for`/`if` init, a handler; in a member function, constructor, destructor, conversion function, friend or member template of a class template; in a local class's member function; in a lambda of a function template, variable template initializer, default member initializer or default argument; in an expansion statement | the definition's variable | the instantiation's copy (every level) | recorded; kinds depend on hash order when the copy is itself templated (**F10**); the definition's variable is used only through a copy | definition's variable used directly; copies through edges; kinds are a union |
| 7 | structured binding | not an entity; its hidden variable is linked as 6; what it refers to is named in the initializer | | recorded | recorded |
| 8 | block-scope static anonymous union member | the union's unnamed object, linked as 6 | its copy | recorded | recorded |
| 9 | function parameter | not an entity of the contract; cannot appear in a constant position by address or value | | n/a | n/a |
| 10 | capture | the closure field is not an entity; the captured variable is row 1, 3, 4 or 6 | | as that row | as that row |
| 11 | enumerator | not odr-usable, not an entity | | n/a | n/a |
| 12 | member function of a local class of a template | re-resolved (`INSTANTIATION`) | the instantiation's member | recorded at instantiation | same |
| 12b | the same, or a member of the current instantiation, as `cleanup` function | the definition's member | the instantiation's member | **missed (F12)** | recorded at the attribute copy |
| 13 | member of a class template named in its own members | re-resolved | the specialization's member | recorded, rolled up | same |
| 14 | closure members (call operator, conversion function, `__invoke`) of a lambda in a template | the rebuilt closure's | the same | recorded, rolled up by role | same |
| 15 | member found through a using-declaration | the target entity | the same | recorded | recorded |
| 16 | specialization of a non-member or member template (`vt<int>`, `ft<1>`, `S::smt<3>`, `o.smt<1>`) | the specialization | the same | recorded, rolled up | same |
| 17 | hidden variable of an expansion statement | unnamed; cannot be written in a kept position | its copy, no edge | no link | no link (residual, section 7) |
| 18 | variable reached through a reflection (`extract<T&>(^^v)`); not D3 | | `v` | **missed (F14)**, also outside templates, IR loads it | recorded `Reflection` |

## 3. The rule

**R1, entity identity.** A pattern witness is recorded on the entity the named declaration declares
(`first(D)`), with no case by scope, and it gives `PatternUnheld` like every other witness. There is no
"local witness".

**R2, declared-from edges.** Every block-scope declaration an instantiation makes from a declaration of the
template definition records an edge between the two *entities*, `(first(copy), first(pattern))`, when they
differ. No filter on what kind of entity the copy declares. D3 makes used (`PatternUnheld`) every entity
reachable from a witnessed entity along edges, through every level of instantiation. The roll-up follows
the edges the other way. R1 and R2 together answer "which entity does the instantiation use": the same one
when the instantiation's declaration declares the same entity (rows 1 to 3), the other end of the edge
when it declares a distinct one (rows 4 to 8).

**R3, witness sites are mark sites.** The template-definition branch of *every* mark site records the
witness, and it lives in the same function as the mark, so a site cannot have one without the other. Today
that is `mark_function_referenced_as` (already), `mark_used_at`, and the two callers of
`queue_var_odr_use` (`build_decl_ref`, the static-data-member arm of the member access).

**R4, kinds are a union (F10).** The kinds of an answer are the union of the kinds of its records and of
every derived clause and roll-up that applies. Nothing depends on the order of evaluation. Only the derived
witness needs a choice, and it is fixed: a clause of the entity's own (D3, then D1, then D2) before a
roll-up; inside D3 the first pattern witness in record order, an entity reached along edges taking the
witness of the entity it is first reached from (breadth first, edges in the order made); a roll-up from
recorded rows in declaration-id order. No hash iteration feeds a first-wins choice.

**K2.** When `cleanup` is copied to an instantiated variable, the function the instantiation declared from
the named one (`find_instantiated_decl`) is recorded `Implicit` when it differs. A record only.

### The alternative I rejected

Keeping 5c48's exception "a block-scope variable the template defines is not used directly, only
through its copies" would keep three existing expectations (`z()::s`, the `t_never()::s` row, the
`m08-protocols-clean` golden) at `NotUsed`. I rejected it: the written declaration's soundness would then
depend on every copy being linked, it keeps a scope test in the witness path (the thing that failed in
F9), and it is inconsistent with every non-local entity, which is already `PatternUnheld` when a template
that is never instantiated names it (`f_pat1()`, `f_pat2` are `N~` rows today). kiln's own IR refers to
the definition's variable (section 6), so a consumer checking the object file would agree. The precision
comes back for locals and non-locals together when units are tracked (design §9 step 11).

## 4. Probe results

Patched build against the build at 5c48. Every row was run at `-fclang-compat=19` and `22` (`run.sh`); the
patched answers are identical at both levels in every probe file.

| finding | repro | 5c48 | patched (19 = 22) | oracle |
|---|---|---|---|---|
| F9 | `f9_.cpp`: `ge`, `gc`, `gd` | `not-used pattern` | `used pattern-unheld,pattern` | clang 19 `used` on the namespace variable |
| F10 | `f10_.cpp`, also `p4_.cpp` line 9 | kinds differ between 19 and 22 | no difference; a templated copy has `via-specialization,pattern-unheld` | |
| P2 (new) | `p2_.cpp`: `ha`, `hf`, `hg`, `N::hi`, `hj`; `h2_.cpp`: `hk` (two specializations), `hm` (two templates), `hn` (lambda), `ho` (local class), `hp` (array), `hq` (reference parameter), `M::hr` | `not-used` | `used pattern-unheld` | clang 19 `used`; IR `ret ptr @ha` with `X<&ha>::get()` (`cg3_.cpp`) |
| P2 controls | `hh` (template never instantiated), `hr` (same name in another namespace) | `not-used` | `not-used` | |
| F11 (new) | `cg2_.cpp`: `cl2(int *)` | `not-used` | `used implicit,pattern-unheld` | IR `call void @_Z3cl2Pi` |
| F12 (new) | `cg2_.cpp`: `C<int>::sf(int *)`, `f9<int>()::L::lf(int *)` | `not-used` | `used implicit` | [temp.inst]: the specialization's member is the one named |
| F13 (new) | `h5_.cpp`: `S::sc`, `S::sd`, `S::sh`; `h8_.cpp`: `S::svt<long>` | `not-used` | `used pattern-unheld,pattern` | the non-template twins `S::sa`, `S::sb`, `S::sg` answer `used named`; clang 19 has the same miss (`referenced` only), so its bit is no oracle here |
| F14 (new, not D3) | `h7_.cpp`: `gv1`, `gc1`, `S::sm` (not in a template); `h6_.cpp`: `gv3` | `not-used` | `used reflection` | IR `load i32, ptr @gv1` |

Regression, `cargo test -p kiln_parse --test odr_uses` on the patched tree (`test_odr_uses_v3.log`):
10 passed, 0 failed. `closure_members_roll_up`, `protocol_uses_are_implicit`, `d3_rolls_up_to_the_template`,
`d3_witness_of_a_local_of_a_non_template`, `fail_closed_answers`, `d2_witness_is_per_class` pass unchanged.
Three expectations change on purpose, all the same answer (R1):

- `d3_witness_of_a_local_of_a_template`: `z()::s` is `Used` with `PatternUnheld` (was `NotUsed`).
- probe table: `t_never()::s` is retagged `@N~`; totals at 22 become `[303, 14, 1]` (were `[304, 13, 1]`);
  still no under-approximation row.
- golden `m08-protocols-clean.odr` (shared with the `clang19/` twin): `rf(type-parameter-0-0 &)::s` and
  `::x` become `used pattern-unheld,pattern`.

All other goldens under `tests/conformance/basic.def.odr/odr-use/` (both levels) are byte-identical. IR and
`-fdump-ast` are byte-identical between the 5c48 and patched binaries on twelve probe files, and
`-fdump-ast` is the same with and without `-fkiln-odr-uses`: every change is a record.

Hunt for the next one, patched binary:

- `h1_.cpp` (46 placements of row 6), `h2_.cpp` (captures, nested member templates, packs, class
  type template arguments, 11 `extern` shapes), `h3`/`h4`/`h5`/`h8` (member access, anonymous unions,
  conversions, literal operators, defaulted comparison, default arguments), `h9` (bindings, enumerators),
  `p3`/`p4`/`p5` (function declarations, local classes, closures, class template members,
  using-declarations, specializations): no `not-used` on an entity an instantiation uses, no difference
  between 19 and 22.
- Corpus hunt (`hunt2_.sh`, a probe-only listing of block-scope variables an instantiation declared
  that have no edge, `hunt-probe.diff`): over the files of `tests/conformance` and `tests/codegen`
  that mention templates (all 6,298, at both levels), every hit is either written code (a local of an
  explicit specialization, of a synthesized comparison, of a friend, an init-capture of a lambda in a
  concept) or an unnamed hidden variable of an expansion statement (row 17). No named copy without an
  edge. The same run diffed the dumps at 19 and 22: 315 files differ, and the ones I read differ in which
  entities exist or in a unit that is invalid at one level; I did not read all 315, so this is not a
  proof of R4 over the corpus. R4 holds by construction (no hash iteration feeds a choice) and by the
  pinned test.

## 5. Change list

The diff `probe.diff` is a working implementation of all of it; take it as the reference, clean it up.

1. `crates/kiln_ast/src/odr_uses.rs`
   - Delete `local_patterns` and `OdrUses::note_local_pattern`.
   - Add `decl_edges: Vec<(DeclId, DeclId)>` with a seen-set, and
     `OdrUses::note_decl_edge(inst, pattern, own)` replacing `note_local_link`. `local_links` stays, written
     only for `own` (an entity one declaration declares), as the step of `pattern_chain`.
   - `Derived.used` holds `{kinds, kind, loc}`. `Derived::compute`: D3 over `patterns` in record order,
     closed breadth-first over the reversed edges; the roll-up of recorded rows in declaration-id order;
     after D1 and D2 a fixpoint over the edges (a used entity gives `ViaSpecialization` to the entity it was
     declared from and to that entity's chain). `put_derived` unions kinds and lets an own clause replace a
     roll-up witness; `roll_up` is the single writer of `ViaSpecialization`.
   - `Ast::odr_use` ORs the derived kinds into the answer in both the recorded and the derived-only path.
2. `crates/kiln_sema/src/odr_uses.rs`
   - Delete `note_odr_local_pattern`.
   - `note_odr_local_link(inst, pattern)`: return unless recording, both first declarations are entities
     and differ, and `inst` is a block-scope declaration; `own` = the copy's entity is a function-local
     variable with no `instantiated_from`; call `note_decl_edge`.
3. `crates/kiln_sema/src/expr.rs`
   - `build_decl_ref`, template-definition branch for variables: always `note_odr_pattern(d, at, kind)`;
     the `is_function_local && DEPENDENT_CTX` case is gone.
   - `mark_used_at`: in a template definition, `note_odr_pattern(d, loc, kind)`.
4. `crates/kiln_sema/src/class/member_expr.rs` (static data member arm, about line 2974): in a template
   definition record `note_odr_pattern(m, loc, odr_name_kind())` where the non-template branch queues the
   use.
5. `crates/kiln_sema/src/templ/subst/anon.rs`: `note_instantiated_cleanup_uses`, called from both
   attribute copies before `subst_attr_nodes`.
6. `crates/kiln_sema/src/meta/mod.rs`, `use_reflected_var`: record `Reflection` on the variable (record
   only), before the "only a specialization has something to instantiate" return.
7. Prefer making R3 structural instead of three hand-placed branches: one helper that holds both branches
   for variables (the non-template `queue_var_odr_use` and the template witness), called by
   `build_decl_ref` and the member access, and an `odr_use_lint` rule that `queue_var_odr_use` has that one
   caller. Same idea for R2: the substituter's `locals` map has 47 insert sites and 10 edge hooks; a single
   `map_local(pattern, inst)` writer that records the edge, with a lint on `.locals.insert(`, makes edge
   completeness a property of the code. Neither is needed for the rows below to pass.

### Rows to pin

In `crates/kiln_parse/tests/odr_uses.rs` (both are in the diff and pass; all fail on 5c48):

- `d3_witness_reaches_the_entity_an_instantiation_declares`: F9 (`ge`, `gc`, `gd`), P2 (`ha`, `N::hb`,
  `hc`, `he` with two specializations, `hf` in a class template member), the control `hd` (`NotUsed`),
  F11/F12 (`cl(int *)`, `C<int>::sf(int *)`, `c3<int>()::L::lf(int *)` with `Implicit`), F13 (`S::sc`,
  `S::sd`, `S::svt<long>`).
- `derived_kinds_do_not_depend_on_the_clang_level`: the F10 source; state and kinds equal at 19 and 22 for
  every entity, and at least one entity has both `PatternUnheld` and `ViaSpecialization`.
- The three changed expectations of section 4.

In `tests/conformance/basic.def.odr/odr-use/` (new goldens, each with its `clang19/` twin):

- a block-scope `extern` row, used and clean twins (sources: `f9_.cpp`, `p2_.cpp`,
  `h2_.cpp` lines 19 to 57);
- a `cleanup` row in templates (`cg2_.cpp`);
- a member-access row (`h5_.cpp`, `h8_.cpp` line 21);
- a reflection row with `-freflection` (`h7_.cpp`, `h6_.cpp` line 17);
- the placement table `h1_.cpp` as one golden (it is the cheapest guard for row 6).

Add to the probe table (`tests/odr_uses/probes.cpp`): one `@Y` row each for F9, P2, F11, F13.

### Spec text

**spec/ast.md §29.6.5, replace the D3 item with:**

> - **D3.** A name resolved in a potentially-evaluated position of a template definition is a pattern
>   witness. The witness is formed in the template-definition branch of every mark site (spec/sema.md
>   §5.2; the sites are the same set), outside a statement already known to be discarded. Its unit is the
>   outermost function that encloses the naming. Until the units are tracked, every pattern witness gives
>   `PatternUnheld`, which is used. A pattern witness alone sets `pattern` and the kind `Pattern`.
>
>   A witness is recorded on the entity that the named declaration declares, whatever scope the
>   declaration is in. A block-scope `extern` declaration or function declaration names the entity with
>   linkage that it redeclares. A block-scope variable that the template defines names itself.
>
>   An instantiation that keeps the position (a template argument in a local's type, an array bound, an
>   attribute argument) keeps the declaration of the template definition in it. What the instantiation
>   uses is the entity that its own declaration declares. So each block-scope declaration that an
>   instantiation makes from a declaration of the template definition records a *declared-from edge*
>   between the two entities, when they differ (`OdrUses::note_decl_edge`). The instantiation's entity is
>   its own (the copy of a block-scope variable the template defines, one per specialization) or one with
>   linkage (the namespace-scope variable of a block-scope `extern` first declared in the template; the
>   function of a block-scope function declaration). An entity with linkage has an edge to each template
>   that declares it. D3 makes used, with `PatternUnheld`, every entity reachable from a witnessed entity
>   along these edges, through every level of instantiation (a static local of a generic lambda's
>   specialization in a function template's specialization).
>
>   The function of a `cleanup` attribute is the one kept position that can name a member of the current
>   instantiation or of a local class. When the attribute is copied to an instantiated variable, the
>   function the instantiation declared from the named one is recorded, with kind `Implicit`.

**§29.6.5, Roll-up: replace the third list item and add a sentence after the list:**

> - for an entity that one block-scope declaration of an instantiation declares (a variable local to a
>   function that an instantiation defined), the entity it was declared from (its declared-from edge);

> The roll-up also follows every declared-from edge: a used entity gives `ViaSpecialization` to each
> entity it was declared from, and to that entity's chain.

**§29.6.5, new paragraph after the roll-up:**

> **Kinds and the witness of a derived answer.** The kinds of an answer are the union of the kinds of its
> records and of every derived clause and roll-up that applies to the entity. The answer does not depend
> on the order in which the clauses are evaluated or in which instantiations were made, so it is the same
> at every clang level that accepts the unit in the same way. When no record has an odr kind, the witness
> is the derived one: a clause of the entity's own (D3, then D1, then D2) goes before a roll-up. Inside
> D3 it is the first pattern witness in record order; an entity reached along edges takes the witness of
> the entity it is first reached from, breadth first, edges in the order they were made.

**§29.6.7, add rows (and keep "There is no known under-approximation"):**

> | D3, a block-scope variable of a template definition that the definition names, when no instantiation uses its copy | the witness's unit is not tracked; the same as for any other entity a template definition names |
> | D3, an entity declared from a witnessed one, when the instantiation that declared it does not keep the naming position (a nested generic lambda that is never called) | an edge says which declaration an entity came from, not which positions were kept |
> | the roll-up along the edge of an entity with linkage: a template's block-scope `extern` or function declaration is `ViaSpecialization` when anything uses the namespace-scope entity | an edge does not say which use came through that declaration |
> | `Reflection` on a variable, when the constant the operation produced is not used | the record is made when the operation runs |

**spec/sema.md §5.2 "Odr-use records":**

- Record-only sites, second item, replace with: "The template-definition branch of every mark site records
  a pattern witness (`note_odr_pattern`) on the first declaration of the function or variable named:
  `mark_function_referenced`, `mark_used_at`, `build_decl_ref` and the static-data-member arm of the class
  member access. A mark site and its template-definition branch are in one function. No branch records in
  an unevaluated operand or a statement already known to be discarded. The witness's unit is the outermost
  function that encloses the naming. A witness made with kind `Implicit` is remembered by entity and
  location, for the instantiation walk. There is no separate witness for a variable local to the template
  being defined."
- Add a record-only item: "The copy of a `cleanup` attribute to an instantiated variable records
  `Implicit` on the function the instantiation declared from the named one. `use_reflected_var` records
  `Reflection` on the variable."
- Roll-up, first item, replace with: "each block-scope declaration it makes from a declaration of the
  template definition (`note_verified_inst_pattern` → `note_odr_local_link` → `OdrUses::note_decl_edge`):
  a variable definition, a block-scope `extern`, a block-scope function declaration, the anonymous union
  object. The edge is between the two entities, when they differ;"
- Mark-site table, reflection row: name `use_reflected_var` (record only) next to `meta/value.rs`.

**Design doc §3.5, "Pattern witnesses and their units", replace the second sentence** ("It is formed for a
function and for a variable that is not local to a function, ...") with:

> It is formed for a function and for a variable, on the entity the named declaration declares, in a
> potentially-evaluated context, outside a statement already known to be discarded. The scope of the
> declaration plays no part: a block-scope declaration of a template can declare an entity with linkage,
> and a type that an instantiation shares with the definition can name a block-scope variable of the
> template. The instantiation then uses the entity its own declaration declares, which the declared-from
> edges give (spec/ast.md §29.6.5).

and, with unit tracking: an entity reached along an edge takes the kind of the witness it is reached from
(`PatternInstantiated` when that witness's unit was instantiated).

## 6. Two wrong-code bugs found on the way (separate rows, not part of this change)

1. **A shared type names the template's static, not the specialization's.** `cg1_.cpp`:
   `template<class T> int* f() { static int s; return X<&s>::get(); }` with `f<int>()` and `f<long>()`.
   kiln emits `@_ZZ1fvE1s = internal global` (the definition's variable) and both specializations call
   `_ZN1XIXadL_ZZ1fvE1sEEE3getEv`; clang 19 calls `_ZN1XIXadL_ZZ1fIiEPivE1sEEE3getEv` and
   `...ZZ1fIlEPivE1s...`. Two specializations share one object and a wrong mangled name.
   [temp.dep.constexpr]/5: the address of a templated entity with static storage is value-dependent.
   Fixing it makes these types dependent, the instantiation then marks its own copy by name, and row 6
   needs the edges only as the fail-closed net.
2. **`cleanup` calls the definition's member.** `cg2_.cpp`: with `cleanup(sf)` naming a member of the
   current instantiation or of a local class, the specialization calls `_ZN1C2sfEPi` and
   `_ZZ2f9vEN1L2lfEPi`, symbols of the template definition. clang 19 has the same defect. The record of
   K2 is on the entity the standard names; codegen should follow it.

## 7. Residuals and open items

- **Hidden variables of expansion statements** have no edge (row 17). They have no name, cannot be written
  in a kept position, and the consumer has no declaration to act on. Either flag them `IMPLICIT` (then
  they are not entities of the dump) or link them; decide with the expansion-statement owner.
- **Comparison category constants** (`mark_used_at` in `class/compare/mod.rs`): with item 3 they get a
  witness in a template definition. Not probed beyond that; they live in a system header.
- **The verifier is not in this PR.** The design's V1 and V2 (§5.4) are step 8 of the plan and no code for
  `KILN_VERIFY_ODR_USES` exists at this head. Four of the seven findings (P2 with a member that reads the
  parameter, F11, F14, and F9 in that shape) are visible in the IR, and V2 would have reported each of
  them mechanically. V1 as designed walks expressions; to cover K1 it has to descend into the
  template arguments and array bounds of the types a definition declares. I recommend V2 as the very next
  package after PR A, before more hand review of D3, and two checks added to V1: the type descent, and
  "every block-scope variable or function declaration that an instantiation made has a declared-from edge
  or declares the same entity as its pattern" (the hunt probe in `hunt-probe.diff` is a rough version).
