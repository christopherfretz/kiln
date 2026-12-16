# Design review: block-extern host walk (package -1839, PR #1814, head 2969bc214)

## 0. Verdict

The three rounds leak because the host is found by one walk and the placement is decided by a
different one, and because the first walk stops on a structural test instead of a positive one.
Recommended: one fail-closed "anchor" walk along the mangler's own context chain, with an explicit
allowlist for the only place where a second relation is needed (a closure written directly at
namespace or class scope). Placement is `is_moved(anchor)`; hosts are the anchor's ordinary
placement chain. This fixes (a) and (b), closes (c) with `Unkeyable`/`Identity`, makes F5 killable,
and keeps `terminate` and variable templates exact.

Evidence base: 55 clang++-19/22 + llvm-nm probes (pre vs post `s/legacy/acme/`), and one run of a
scratch test at 2969bc214 over probes p01-p49 that recorded what the head does
(`probes/kiln_head_results.txt`). That run found 15 fail-open shapes, more than were filed. The
proposed walk itself was NOT executed (cargo was ruled out mid-review); its answers in section 3
are hand-traced from the context chains that run printed. Items marked "read, not run" are from
code reading only.

## 1. Root cause

Three relations exist and the head mixes them:

- R1, the mangler's chain: `local_extern_ns` (kiln_abi/src/mangle.rs:534-557) walks raw `ctx()`
  from the block declaration to the first namespace. This alone decides the name.
- R2, identity placement: `placement_parent` (movement.rs:482-496) over `identity_parent`
  (identity.rs:130-132). It answers "where does this entity's NAME live", so it maps a block-scope
  function straight to its target namespace, and a closure to its semantic context.
- R3, the written owner: `closure_owner` (kiln_ast/src/lambda.rs:257; spec/ast.md:8436-8465). It
  can return a parameter, a template parameter, a field, a concept, a namespace.

`block_host_path` (movement.rs:169-200) alternates R3 (line 182) and R2 (line 186) and ends at the
first node whose R2 parent is a namespace (187-193). Nothing checks that this node is a declaration
a plan can select, or that the namespace is the one R1 named. `place_block_externs` then decides
with `is_moved(*hosts.first()?)` (215-216), and `is_moved` (311-323) re-walks R2 only.

- (a): for a generic lambda `hosts.first()` is the call-operator specialization (pushed at 194-196).
  `is_moved` goes operator -> closure -> `semantic_parent(closure)` = namespace at line 320 and never
  sees the variable that line 182 followed. Two walks, two answers.
- (b): line 182 goes closure -> parameter of block-scope `finish`; line 186 then asks R2 for
  `finish`, and `identity_parent` teleports to the namespace (identity.rs:131). `finish` is pushed
  as if it were the namespace-level unit; `run` is never reached. The mangler's chain meanwhile is
  closure -> `run` -> namespace (probe p05), so R1 had the right answer.
- (c): line 182 returns the `TemplateTypeParm`; its context is the namespace (probe p06), so
  187-192 accept a template parameter as the unit. `is_moved(TemplateTypeParm)` is false.
- F5: the depth guard (line 199) is shadowed in projection by `hosts.first()?` (216), so only
  attribution can observe it, and no test nests deep enough.

Each round added a kind-specific stop for the filed kind. The class is "a node whose R2 parent is a
namespace but which is not a unit" plus "any R3 step above `hosts.first()`"; both stay open for
every kind not yet filed. The scratch run confirms it is wider than filed:

- (c) also for class templates, variable templates and non-type defaults (p07, p27, p28, p46, p47, p49).
- (b) nested twice, including the inner block function's own row (p24).
- (a) with a local class inside the generic lambda (p13) and a generic lambda variable (p48).
- N1 (read, not run): move the namespace and retain a specialization whose body holds the block
  declaration. The decision is false but line 229 keeps only true decisions, so the key encoder's
  `is_moved` walks to the selected namespace and projects a move.
- N2 (read, not run): list a generic lambda's `operator()` specialization as retained (accepted by
  lines 106-110). `hosts.first()` is retained, the block declaration stays, the unit moves.
- N3: alias template `template<class T> using A = decltype([]{ extern int counter; ... })`. Kiln and
  clang 19/22 name the USE site's namespace (`_ZN4user7counterE`, p40), GCC 16.1 the alias's. The
  head's only host is `legacy::A`; a move of `user::call` has no edge (clang: `_ZN4acme7counterE`).

## 2. Design

Options:

- (iii) reviewer's direction (decide from the validated path; continue through block-scope
  declarations and template parameters). Fixes the two-walk split and the filed kinds, but keeps
  alternating R2 and R3 and keeps the structural stop. N3 stays open and the next kind leaks again.
- (i) one shared total walk over every DeclKind with a mapping per kind. Right architecture, but a
  full mapping needs a template-parameter -> template back-pointer that the AST does not have
  (`TemplateInfo` only points downward, templates.rs:58-67), and each mapped kind is a new claim.
- (ii) positive allowlist of verified steps, everything else closed.

Recommendation: (i)'s single walk with (ii)'s discipline, built on R1 instead of R2/R3.

Three facts make it small:

1. The name's namespace is R1's. So walk R1's chain; the host then cannot be in another namespace.
2. A declaration inside a function body or lambda has no placement of its own. Its text sits in
   exactly one class- or namespace-scope declaration, the ANCHOR: the outermost function on the
   chain, or the written owner of a closure that sits directly at namespace or class scope.
3. From the anchor upward everything is an ordinary member, specialization or template, which is
   what `is_moved`/`placement_parent` were reviewed for. So `moves = is_moved(anchor)`.

R3 is consulted in exactly two places: to name the anchor of a scope-level closure (explicit
table), and as a cross-check for a nested closure (owner must lie inside the context R1 walks).

```rust
pub struct BlockHost { pub anchor: DeclId, pub hosts: Vec<DeclId> }

pub fn block_host(ast: &Ast, r: DeclId) -> Option<BlockHost> {
    let ns = ast.entity_key(kiln_abi::mangle::local_extern_ns(ast, r)?);   // R1
    let mut fuel = Fuel(MAX_DEPTH);                 // one budget, one guard site (G1)
    let mut cur = ast.semantic_parent(r)?;
    let mut anchor = None;
    loop {
        fuel.step()?;
        let k = kind(cur);
        if is_ns(k) { if ast.entity_key(cur) != ns { return None } break }   // G5
        if ast.closure_lambda(cur).is_some() {
            let owner = ast.closure_owner(cur)?;
            let ctx = through_linkage(ast, ast.closure_owner_default(cur))?;
            cur = if is_fn(kind(ctx)) || ast.closure_lambda(ctx).is_some() {
                reaches(ast, owner, ctx, &mut fuel)?;                       // G4: owner inside ctx
                ctx
            } else { match kind(owner) {                                    // G3: scope-level closure
                ParmVar => ast.decls.get(owner).ctx().filter(|&f| is_fn(kind(f)))?,
                k if is_fn(k) => owner,
                Var | VarTemplateSpecialization | VarTemplatePartialSpecialization | Field
                | TypeAlias | Typedef | Concept | Enum => { anchor = Some(owner); ast.semantic_parent(owner)? }
                k if is_record(k) && ast.closure_lambda(owner).is_none() =>
                    { anchor = Some(owner); ast.semantic_parent(owner)? }
                _ => return None,     // template parameters, namespace/TU (static_assert), bindings, rest
            } };
            continue;
        }
        if is_fn(k) { anchor = Some(cur) } else if !is_record(k) { return None }   // G2
        cur = ast.semantic_parent(cur)?;       // never identity_parent: no teleport
    }
    let anchor = anchor.filter(|&a| !ast.is_block_scope_extern(a))?;       // G7: never a block declaration
    let (mut d, mut hosts) = (anchor, Vec::new());  // phase 2: the chain is_moved itself walks
    loop {
        fuel.step()?;
        d = canonical_selection(ast, d);
        if is_ns(kind(d)) { return (d == ns).then_some(BlockHost { anchor, hosts }) }  // G5
        let parent = placement_parent(ast, d)?;                                       // G6
        if is_spec(ast, d) || is_ns(kind(parent)) || namespace_level(ast, d) { hosts.push(d) }
        d = parent;
    }
}
```

Fail-closed contract: `None` unless every context is a function, class, closure or namespace; every
nested closure's owner is inside its context; every scope-level closure's owner is a listed kind;
both phases end at the mangler's namespace; total steps <= MAX_DEPTH. `None` means `Unkeyable(d)`
in projection, `AttributionUnknown::Identity` in attribution, `Uncertified` in the bound, as today.

Why inner entries no longer matter: a specialization below the anchor (a generic lambda's
`operator()<int>`) is not on the anchor's placement chain, so it is neither a decision input nor a
host. That removes (a), N2, and the `Identity` row the head gives p03 for an unkeyable operator.

Two small additions keep the walk's answer the only answer and bound over-refusal:

- `block_stays: FxHashSet<DeclId>` holds the false decisions; `is_moved` returns `Some(false)` for
  them before walking parents (movement.rs:314). Fixes N1.
- In `place_block_externs`, skip a block declaration whose target namespace path does not start
  with `rename.from` (same test as `selection`, movement.rs:299-300). Sound: its anchor is a member
  of that namespace subtree by R1, and nothing there can be selected. Without this, one closed
  shape anywhere in a TU (any header) would refuse every plan; the stricter walk makes that matter.

## 3. C++ facts and answers

All names from `probes/results.txt` (clang 19 and 22 agree unless noted; GCC 16.1 spot checks in
`probes/gcc_results.txt`). "pre -> post" is `U _ZN6legacy7counterE -> U _ZN4acme7counterE` unless
stated. Head column: scratch run, moving every namespace-level member of `legacy`.
"WRONG" = plan Ok, projected key unchanged.

| probe | host shape | clang | head | design |
|---|---|---|---|---|
| p01 | function body (the `terminate` shape) | `finish`: legacy -> acme | ok, exact | anchor `run`; same |
| p02, p48 | (a) generic lambda, variable initializer | legacy -> acme | WRONG | anchor `v`; moves |
| p03 | (a) generic lambda, default argument | legacy -> acme | WRONG, attr Identity | anchor `g`; moves, exact |
| p04 | (a) lambda nested in generic lambda | legacy -> acme | WRONG | anchor `v`; moves |
| p13 | local class method inside generic lambda | legacy -> acme | WRONG | anchor `v`; moves |
| p05 | (b) lambda in default arg of block-scope `finish` | `finish`, `counter`: legacy -> acme | `counter` WRONG, reverse query misses it | anchor `run` for both; edge to `run` |
| p24 | (b) nested twice | `inner`, `outer`, `counter` -> acme | `counter`, `inner` WRONG | anchor `run` for all three |
| p06, p42, p49 | (c) default type argument, function template | legacy -> acme | WRONG, attr Identity | closed (G3) |
| p07, p46 | default non-type argument | legacy -> acme | WRONG | closed (G3) |
| p27, p47, p28 | default argument of class / variable template | legacy -> acme | WRONG | closed (G3) |
| p26 | default argument of a member template | legacy -> acme | ok | closed (G3); over-refusal vs head |
| p08, p11 | lambda in return type / noexcept | legacy -> acme (p11: no symbol) | ok | anchor `f`; same |
| p12, p16, p31 | concept, enumerator, alias | acme (p12/p16: no symbol) | ok | anchor = that declaration; same |
| p18, p19, p43 | base clause, NSDMI, class-template NSDMI | legacy -> acme | ok | anchor class / field; same |
| p21 | default argument of a lambda's own parameter | legacy -> acme | ok | owner -> outer operator -> `v`; same |
| p14, p22, p61 | out-of-line member, explicit spec, nested-ns function | semantic namespace -> acme | ok | same (walk is semantic) |
| p15 | friend defined in class | legacy -> acme | ok, host `S` | anchor `get`, hosts `get`, `S` |
| p25, p32, p41, p44, p29 | generic/template bodies, template default arg, var-template init and spec | legacy -> acme | ok | same; hosts spec + template |
| p17 | structured binding initializer | legacy -> acme | ok, attr Identity | same |
| p09, p40 | alias template lambda | `counter` / `_ZN4user7counterE`, unchanged by the legacy move; follows `user` | refused by an unrelated Unkeyable; false edge to `A`, none to `user::call` | closed (G4); legacy move unaffected (prefilter) |
| p20 | F6 | clang 19 `counter`, clang 22 / GCC `_ZN6legacy7counterE` | legacy name at both levels | unchanged |
| p50 / p60 | 30 / 10 nested lambdas | legacy -> acme | not run | closed (G1) / exact |
| p62 | (c) shape in namespace `other`, move in `legacy` | `_ZN5other7counterE` unchanged | not run | plan Ok; that row Identity |
| p10, p30 | requires-clause, type-constraint argument | no symbol; kiln has no row | no row | nothing to answer |

Not traced at head (probe batch cancelled): p51-p59 (requires-expression in an initializer,
out-of-line static member initializer, member-function and friend default arguments, inline static
member, constructor initializer, local-class NSDMI, class-template member). Clang moves all of
them to acme. The walk either follows the owner back to the mangler's namespace or closes on G3/G5.

Acceptance shapes. `terminate` (c++config.h:320-325 here): block function declaration in the body
of `std::__terminate`, itself under a braceless `extern "C++"`. Chain: `__terminate` ->
(LinkageSpec, looked through by `semantic_parent`, linkage.rs:805) -> `std`. Anchor and only host
`__terminate`: identical to p01, which the head already answers exactly at both compat levels.
Variable templates (part B) never enter this walk; it runs only for `is_block_scope_extern`
declarations. Implementer check: over `<bits/stdc++.h>` assert no block-extern row is `Identity`.

## 4. Implementer spec

Change (all in `crates/kiln_sema/src/bmi_ast/inst/identity/movement.rs`; no API change for
`attribution.rs:446` or `bounds.rs:64`):

1. Add `block_host` as above with helpers `is_fn`, `is_record`, `is_ns`, `through_linkage`
   (skip LinkageSpec/Export), `reaches(owner, ctx)` (raw `ctx()` walk, compare by `entity_key`,
   shares the fuel), `Fuel::step`.
2. Delete `block_host_path`. `block_extern_hosts(ast, d)`: keep the C-linkage early exit; for each
   block redeclaration extend with `block_host(ast, r)?.hosts`.
3. `place_block_externs`: per declaration `d`: target namespace via `local_extern_ns` (`None` ->
   `Unkeyable(d)`); `continue` if its `namespace_path` is `None` or does not start with
   `rename.from`; `moving = is_moved(block_host(d)?.anchor)?` (either `None` -> `Unkeyable(d)`);
   keep the consistency checks of lines 218-227; at the end extend `moved` with the true ids and
   `block_stays` with the false ids.
4. `is_moved`: `if self.retained.contains(&d) || self.block_stays.contains(&d) { return Some(false) }`.
5. No kind-specific stop may be added outside the two `match` sites. A new shape is a new arm plus
   its twin, or it stays closed.

Twin tests (each: pre-image plan and record, overlay parse for the projected key, clang name pinned):

| twin | source (in `namespace legacy`) | expected |
|---|---|---|
| T1 | p02, p03, p04, p13, p48 | key of `counter` moves with the unit; equals overlay key; implicit edge to the unit only |
| T2 | p05, p24 | every block row moves with `run`; `symbols_depending_on([key(run)])` lists `counter`, `inner`, `outer` |
| T3 | p06, p07, p27, p28 | `DeclIdentityMove::new` -> `Unkeyable`; attribution `Identity`; bound `Uncertified` |
| T4 | p62 | plan Ok; `other`'s row `Identity`; `legacy` rows exact |
| T5 | p40 with move `legacy`, then with move `user` | legacy: plan Ok, key unchanged (clang unchanged); user: `Unkeyable`; attribution `Identity` |
| T6 | p50 and p60 | 30 levels: `Unkeyable`, `Identity`, `Uncertified`; 10 levels: exact, moves |
| T7 | section 1 N1: move `[namespace legacy]`, retain `run<int>` | key of `finish` unchanged; with `[run]` moved and nothing retained it changes |
| T8 | section 1 N2: move `run`, retain the lambda's `operator()<int>` | key of `counter` moves |
| T9 | p15 with only the friend selected, and with only `S` | `counter` follows the same decision as `get`'s own key in both |
| T10 | p21, p18, p19, p43, p12, p16, p31, p08 | unchanged from head (regression pins for the owner table) |
| T11 | p26 | `Unkeyable` (documented over-refusal) |
| T12 | existing tests in `linkage_attribution/block_extern.rs`, `decl_identity_move/block_externs.rs` | unchanged, including `hosts == owners` at block_extern.rs:331-335 |

Mutants (guard -> killing test):

| guard | mutant | killed by |
|---|---|---|
| G1 fuel | `step` never fails | T6 (30 levels must be `Identity`; this is F5's missing test, assert on attribution because projection alone can be shadowed) |
| G2 non-record, non-function context | `continue` instead of `None` | not reachable from source; unit test on a hand-built arena (precedent `bounds.rs:96-138`) |
| G3 owner table default | template parameter treated as anchor | T3 (plan would be Ok with an unchanged key) |
| G3 namespace owner | namespace treated as anchor | existing `missing_host_is_not_an_empty_dependency_set` |
| G4 `reaches` | skipped | T5 user side (would certify a shape where kiln and GCC disagree) |
| G5 namespace equality | skipped | hand-built arena (owner chain ending in another namespace) |
| G6 missing placement parent | `Some` | existing `bounds.rs` unit test |
| G7 anchor is a block declaration | filter removed | hand-built arena; from source it is (b), so T2 also pins it |
| prefilter | never skip / always skip | T4 / T3 |
| `block_stays` in `is_moved` | removed | T7 |
| anchor overwrite by outer function | keep first function | T2 (anchor would be the lambda operator), T1 p13 |
| scope-level closure sets anchor | not set | T1 p02 (falls back to the operator: (a) again) |
| consistency checks 218-227 | removed | existing split-chain tests |

`spec/abi.md` "Namespace identities (WP-5356)": replace from "A member follows its class." through
"...and the bound is uncertified." (about lines 2826-2834) with:

> For C++ linkage the target namespace is the first namespace on the declaration's semantic context
> chain, the chain the mangler walks. The anchor of a block declaration is the outermost
> declaration on that chain that is not inside a function body or lambda: a function, or, for a
> closure written directly at namespace or class scope, the declaration that owns its
> lambda-expression (a variable, field, alias, concept, enumeration or class; a function for its
> signature; the function of a parameter for a default argument). The block declaration moves
> exactly when its anchor moves under the ordinary placement rule (spec/ast.md §18.12.9). A
> specialization inside a lambda or function body never decides it. The hosts are the selectable
> declarations on the anchor's placement chain: the namespace-level unit, each specialization and
> partial specialization on the way, and a friend together with its defining class. The walk is
> certified only if every context is a function, class, closure or namespace, a closure nested in a
> function or lambda has its owner inside that context, a closure at namespace or class scope has
> an owner of a listed kind, and the chain ends at the mangler's namespace within the depth limit.
> Otherwise projection fails with `Unkeyable`, attribution reports `Identity` and the bound is
> uncertified. This covers a lambda in a default template argument, in a `static_assert`, in an
> alias template (Clang places its closure at the use; GCC at the alias) and chains past the depth
> limit. A block declaration whose target namespace lies outside the moved prefix cannot be affected
> by a plan and never refuses it. A block declaration inside a retained specialization keeps its
> placement even when its namespace is selected.

Keep the following sentence on `Incomplete(NotWritten)` and the C-linkage paragraph. In
`spec/ast.md` §18.12.9 (line 14697) replace "including through a member function or a lambda"
with a pointer to this rule.

## 5. F6

Do not mimic clang 19. Probe p20: clang 19 gives `U counter` before and after the rename, clang 22
and GCC 16.1 give `_ZN6legacy7counterE`, and kiln at head gives the mangled name at both compat
levels. [dcl.link]/4 takes the innermost linkage-specification, here `extern "C++"`; clang 19's
answer is a defect that clang 22 fixed, and copying it would make two namespaces' block
declarations collide on one unmangled symbol and would remove a host edge that the standard
semantics need. The shape is rare and compat 19 exists for layout and numbering agreement, not for
reproducing fixed bugs. Record it as a known difference in `spec/abi.md` and pin kiln's name at
both levels in one test.

